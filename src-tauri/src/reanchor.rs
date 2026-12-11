//! Moving a PR's pending comments to its current head when the review page
//! opens it (PLAN §5.8).

use std::collections::HashMap;
use std::path::Path;

use docent_git::{BoundClone, ChangedFile, DiffOptions, FileDiff, FileStatus, Git, PrWorktreePath};
use docent_store::{Anchor, Draft, LineChange, Side, Store, StoreError, reanchor};

use crate::changed_files::{PullRange, pr_worktree};
use crate::command_error::CommandError;

/// Moves `range`'s PR's pending comments written on another head to
/// `range.head_sha`, marking those whose lines changed stale, and returns
/// all of the PR's, oldest first. Nothing is recorded until every comment's
/// place is known, so a git failure changes none of them.
pub async fn reanchor_drafts(
    store: &Store,
    git: &Git,
    worktrees: &Path,
    range: &PullRange,
) -> Result<Vec<Draft>, CommandError> {
    let repo = store
        .watched_repo_named(&range.host, &range.owner, &range.repo)
        .await?;
    let drafts = store.drafts(repo.id, range.number).await?;
    let behind: Vec<&Draft> = drafts
        .iter()
        // A stale one's lines may be back, even at the head it was written on.
        .filter(|draft| draft.stale || draft.head_sha != range.head_sha)
        .collect();
    if behind.is_empty() {
        return Ok(drafts);
    }
    let (clone, dest) = pr_worktree(store, git, worktrees, range).await?;
    let pull = Pull {
        git,
        clone,
        dest,
        base: &range.base_sha,
    };
    let new_files = pull.files_at(&range.head_sha).await?;
    let mut old_files = HashMap::new();
    let mut placed = Vec::new();
    for draft in behind {
        let head = draft.head_sha.as_str();
        if !old_files.contains_key(head) {
            old_files.insert(head, pull.files_if_there(head).await?);
        }
        let anchor = match &old_files[head] {
            Some(old_files) => {
                let (old, new) = (file(old_files, &draft.path), file(&new_files, &draft.path));
                pull.place(&draft.anchor, old, new).await?
            }
            None => None,
        };
        placed.push((draft, anchor));
    }
    for (draft, anchor) in placed {
        let (from, to) = (&draft.head_sha, &range.head_sha);
        match store
            .reanchor_draft(draft.id, from, to, anchor.as_ref())
            .await
        {
            // The user may drop a comment meanwhile.
            Ok(_) | Err(StoreError::DraftNotFound(_)) => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(store.drafts(repo.id, range.number).await?)
}

/// The PR's file listed under `path`, which is how a comment names it on
/// either side of the diff.
fn file<'a>(files: &'a [ChangedFile], path: &str) -> Option<&'a ChangedFile> {
    files.iter().find(|file| file.path == path)
}

/// The PR's open worktree, and the base its files are compared with.
struct Pull<'a> {
    git: &'a Git,
    clone: BoundClone,
    dest: PrWorktreePath,
    base: &'a str,
}

impl Pull<'_> {
    /// The files the PR changes as of `head`.
    async fn files_at(&self, head: &str) -> Result<Vec<ChangedFile>, CommandError> {
        let (clone, remote) = (&self.clone.path, &self.clone.remote);
        Ok(self
            .git
            .changed_files(clone, remote, &self.dest, self.base, head)
            .await?)
    }

    /// The files the PR changed as of a comment's `head`, or `None` if the
    /// clone no longer has that commit.
    async fn files_if_there(&self, head: &str) -> Result<Option<Vec<ChangedFile>>, CommandError> {
        let clone = &self.clone.path;
        if !self.git.has_commit(clone, &self.dest, head).await? {
            return Ok(None);
        }
        self.files_at(head).await.map(Some)
    }

    /// Where `anchor`, read on `old`, belongs on `new`: the same file at the
    /// comment's head and at the new one. `None` if it is stale.
    async fn place(
        &self,
        anchor: &Anchor,
        old: Option<&ChangedFile>,
        new: Option<&ChangedFile>,
    ) -> Result<Option<Anchor>, CommandError> {
        let (Some(old), Some(new)) = (old, new) else {
            return Ok(None);
        };
        let Anchor::Lines { side, .. } = anchor else {
            let deleted = |file: &ChangedFile| file.status == FileStatus::Deleted;
            // A comment on deleting the file stands while the PR deletes it.
            let gone = deleted(new) && !deleted(old);
            return Ok((!gone).then_some(*anchor));
        };
        let blob = |file: &ChangedFile| match side {
            Side::Left => file.old_blob.clone(),
            Side::Right => file.new_blob.clone(),
        };
        let (Some(old), Some(new)) = (blob(old), blob(new)) else {
            return Ok(None);
        };
        let diff = self
            .git
            .file_diff(
                &self.clone.path,
                &self.dest,
                Some(&old),
                Some(&new),
                DiffOptions::default(),
            )
            .await?;
        // A side that is now binary or too large has no lines to comment on.
        let FileDiff::Text { hunks, .. } = diff else {
            return Ok(None);
        };
        let changes: Vec<LineChange> = hunks
            .iter()
            .map(|hunk| LineChange {
                old_start: hunk.old_start,
                old_lines: hunk.old_lines,
                new_start: hunk.new_start,
                new_lines: hunk.new_lines,
            })
            .collect();
        Ok(reanchor(anchor, Some(&changes)))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::Fixture;
    use docent_store::NewDraft;

    impl Fixture {
        async fn draft(&self, path: &str, anchor: Anchor, head: &str) -> Draft {
            let draft = NewDraft {
                path: path.into(),
                anchor,
                body: "Hm.".into(),
                head_sha: head.into(),
            };
            self.store.create_draft(self.repo, 7, &draft).await.unwrap()
        }

        async fn drafts(&self) -> Vec<Draft> {
            self.store.drafts(self.repo, 7).await.unwrap()
        }

        /// Re-anchors to `head`, against `main` as it is now.
        async fn reanchor(&self, head: &str) -> Result<Vec<Draft>, CommandError> {
            self.reanchor_on("main", head).await
        }

        /// Re-anchors to `head`, with the PR targeting branch `base`.
        async fn reanchor_on(&self, base: &str, head: &str) -> Result<Vec<Draft>, CommandError> {
            let range = self.range(base, head);
            reanchor_drafts(&self.store, &self.git, self.data.path(), &range).await
        }
    }

    fn lines(side: Side, start: u64, end: u64) -> Anchor {
        Anchor::Lines { side, start, end }
    }

    /// `draft` as it is once moved to `anchor` at `head`.
    fn moved(draft: &Draft, anchor: Anchor, head: &str) -> Draft {
        Draft {
            anchor,
            head_sha: head.into(),
            stale: false,
            ..draft.clone()
        }
    }

    /// `draft` marked stale, keeping the lines and head it was written on.
    fn stale(draft: &Draft) -> Draft {
        Draft {
            stale: true,
            ..draft.clone()
        }
    }

    #[tokio::test]
    async fn new_side_comments_follow_their_lines_and_changed_ones_go_stale() {
        let f = Fixture::new(&[("a.txt", "1\n2\n3\n4\n5\n")]).await;
        let old = f.push(&[("a.txt", "1\n2\nthree\n4\nfive\n")]).await;
        let kept = f.draft("a.txt", lines(Side::Right, 3, 4), &old).await;
        let changed = f.draft("a.txt", lines(Side::Right, 5, 5), &old).await;
        let new = f.push(&[("a.txt", "0\n1\n2\nthree\n4\n5!\n")]).await;

        let drafts = f.reanchor(&new).await.expect("re-anchors");

        let expected = vec![
            moved(&kept, lines(Side::Right, 4, 5), &new),
            stale(&changed),
        ];
        assert_eq!(drafts, expected);
        assert_eq!(f.drafts().await, expected, "the store has them too");
    }

    /// Old-side lines are the merge base's, so they move only when the PR
    /// takes in a newer base. A renamed file's old side is under its old name.
    #[tokio::test]
    async fn old_side_comments_follow_a_base_that_moved() {
        let f = Fixture::new(&[("a.txt", "1\n2\n3\n4\n5\n"), ("b.txt", "1\n2\n3\n4\n")]).await;
        f.sh_git(&["mv", "b.txt", "c.txt"]);
        let old = f.push(&[("a.txt", "1\n2\n3\n4\nfive\n")]).await;
        let kept = f.draft("a.txt", lines(Side::Left, 5, 5), &old).await;
        let changed = f.draft("a.txt", lines(Side::Left, 2, 3), &old).await;
        let renamed = f.draft("c.txt", lines(Side::Left, 2, 2), &old).await;
        f.sh_git(&["checkout", "--quiet", "main"]);
        f.commit(&[
            ("a.txt", "0\n1\ntwo\n3\n4\n5\n"),
            ("b.txt", "0\n1\n2\n3\n4\n"),
        ]);
        f.sh_git(&["checkout", "--quiet", "pr"]);

        // The base moved on, but the PR doesn't have it yet.
        let pushed = f.push(&[("a.txt", "1\n2\n3\n4\nFIVE\n")]).await;
        let drafts = f.reanchor(&pushed).await.expect("re-anchors");
        let [kept, changed, renamed] =
            [&kept, &changed, &renamed].map(|draft| moved(draft, draft.anchor, &pushed));
        assert_eq!(drafts, [kept.clone(), changed.clone(), renamed.clone()]);

        f.sh_git(&["merge", "--quiet", "--no-edit", "main"]);
        let merged = f.open().await;
        let drafts = f.reanchor(&merged).await.expect("re-anchors");
        assert_eq!(
            drafts,
            [
                moved(&kept, lines(Side::Left, 6, 6), &merged),
                stale(&changed),
                moved(&renamed, lines(Side::Left, 3, 3), &merged),
            ]
        );
    }

    /// The base can take in the PR's first commits, which become part of the
    /// old side. The head needn't move for that.
    #[tokio::test]
    async fn old_side_comments_follow_a_base_that_takes_in_the_prs_commits() {
        let f = Fixture::new(&[("a.txt", "1\n2\n3\n4\n5\n6\n")]).await;
        let first = f.commit(&[("a.txt", "0\n1\ntwo\n3\n4\n5\n6\n")]);
        let head = f.push(&[("a.txt", "0\n1\ntwo\n3\n4\n5\nsix\n")]).await;
        let kept = f.draft("a.txt", lines(Side::Left, 5, 5), &head).await;
        let changed = f.draft("a.txt", lines(Side::Left, 2, 2), &head).await;
        f.sh_git(&["update-ref", "refs/heads/main", &first]);

        let drafts = f.reanchor(&head).await.expect("re-anchors");

        let anchors: Vec<_> = drafts.iter().map(|d| (d.anchor, d.stale)).collect();
        assert_eq!(
            anchors,
            [(lines(Side::Left, 6, 6), false), (changed.anchor, true),]
        );
        assert_eq!(drafts[0].id, kept.id);
    }

    /// A file the PR no longer changes is gone from it: GitHub takes no
    /// comment there, even where the file itself is still in the repo.
    #[tokio::test]
    async fn line_comments_on_a_file_that_left_the_pr_go_stale() {
        let f = Fixture::new(&[("a.txt", "1\n2\n"), ("b.txt", "1\n2\n")]).await;
        let old = f
            .push(&[("a.txt", "1\ntwo\n"), ("b.txt", "1\ntwo\n")])
            .await;
        let deleted = f.draft("a.txt", lines(Side::Right, 1, 1), &old).await;
        let reverted = f.draft("b.txt", lines(Side::Right, 1, 1), &old).await;
        f.sh_git(&["rm", "--quiet", "a.txt"]);
        let new = f.push(&[("b.txt", "1\n2\n")]).await;

        let drafts = f.reanchor(&new).await.expect("re-anchors");

        assert_eq!(drafts, [stale(&deleted), stale(&reverted)]);
    }

    #[tokio::test]
    async fn file_comments_stay_unless_their_file_is_gone() {
        let f = Fixture::new(&[("a.txt", "1\n"), ("b.txt", "1\n"), ("c.txt", "1\n")]).await;
        f.sh_git(&["rm", "--quiet", "c.txt"]);
        let old = f
            .push(&[("a.txt", "2\n"), ("b.txt", "2\n"), ("d.txt", "new\n")])
            .await;
        let edited = f.draft("a.txt", Anchor::File, &old).await;
        let deleted = f.draft("b.txt", Anchor::File, &old).await;
        // The comment is on deleting the file, which the PR still does.
        let on_deletion = f.draft("c.txt", Anchor::File, &old).await;
        let dropped = f.draft("d.txt", Anchor::File, &old).await;
        f.sh_git(&["rm", "--quiet", "b.txt", "d.txt"]);
        let new = f.push(&[("a.txt", "3\n")]).await;

        let drafts = f.reanchor(&new).await.expect("re-anchors");

        assert_eq!(
            drafts,
            [
                moved(&edited, Anchor::File, &new),
                stale(&deleted),
                moved(&on_deletion, Anchor::File, &new),
                stale(&dropped),
            ]
        );
    }

    /// A force-pushed head is normally pinned, but its pin goes when the PR
    /// closes or the repo is cloned again.
    #[tokio::test]
    async fn a_comment_whose_head_is_gone_goes_stale() {
        let f = Fixture::new(&[("a.txt", "1\n2\n")]).await;
        let gone = f.push(&[("a.txt", "1\ntwo\n")]).await;
        let on_gone = f.draft("a.txt", lines(Side::Right, 1, 1), &gone).await;
        let file_on_gone = f.draft("a.txt", Anchor::File, &gone).await;
        f.sh_git(&["reset", "--quiet", "--hard", "main"]);
        let old = f.push(&[("a.txt", "1\nTWO\n")]).await;
        let on_old = f.draft("a.txt", lines(Side::Right, 1, 1), &old).await;
        let new = f.push(&[("a.txt", "0\n1\nTWO\n")]).await;
        let pin = format!("refs/docent/up/pull/7/{gone}");
        f.sh_git(&["update-ref", "-d", &pin]);
        f.sh_git(&["reflog", "expire", "--expire=now", "--all"]);
        f.sh_git(&["gc", "--quiet", "--prune=now"]);

        let drafts = f.reanchor(&new).await.expect("re-anchors");

        assert_eq!(
            drafts,
            [
                stale(&on_gone),
                stale(&file_on_gone),
                moved(&on_old, lines(Side::Right, 2, 2), &new),
            ]
        );
    }

    /// A failure may pass, so it must not cost the user a comment: not even
    /// the ones already placed when it happens.
    #[tokio::test]
    async fn a_git_failure_is_an_error_and_marks_nothing() {
        let f = Fixture::new(&[("a.txt", "1\n2\n"), ("b.txt", "1\n2\n")]).await;
        let old = f
            .push(&[("a.txt", "1\ntwo\n"), ("b.txt", "1\ntwo\n")])
            .await;
        let placed = f.draft("a.txt", lines(Side::Right, 1, 1), &old).await;
        let changed = f.draft("a.txt", lines(Side::Right, 2, 2), &old).await;
        let failing = f.draft("b.txt", lines(Side::Right, 1, 1), &old).await;
        let blob = f.sh_git(&["rev-parse", "pr:b.txt"]);
        let new = f
            .push(&[("a.txt", "0\n1\n2\n"), ("b.txt", "0\n1\ntwo\n!\n")])
            .await;
        let object = f
            .clone
            .path()
            .join(".git/objects")
            .join(&blob[..2])
            .join(&blob[2..]);
        let aside = f.data.path().join("object");
        std::fs::rename(&object, &aside).unwrap();

        let err = f.reanchor(&new).await.unwrap_err();

        assert_eq!(err.kind, "git_failed");
        assert_eq!(f.drafts().await, [placed, changed, failing]);

        std::fs::rename(&aside, &object).unwrap();
        let drafts = f.reanchor(&new).await.expect("re-anchors once git works");
        let stale: Vec<bool> = drafts.iter().map(|draft| draft.stale).collect();
        assert_eq!(stale, [false, true, false]);
    }

    /// A stale comment keeps the lines and head it was written on, so it is
    /// right again if the PR goes back to them.
    #[tokio::test]
    async fn a_stale_comment_is_freed_when_its_lines_come_back() {
        let f = Fixture::new(&[("a.txt", "1\n2\n")]).await;
        let old = f.push(&[("a.txt", "1\ntwo\n")]).await;
        let draft = f.draft("a.txt", lines(Side::Right, 2, 2), &old).await;
        let edited = f.push(&[("a.txt", "1\nTWO\n")]).await;
        let drafts = f.reanchor(&edited).await.expect("re-anchors");
        assert_eq!(drafts, [stale(&draft)]);

        f.sh_git(&["reset", "--quiet", "--hard", &old]);
        assert_eq!(f.open().await, old);
        let drafts = f.reanchor(&old).await.expect("re-anchors");

        assert_eq!(drafts, [draft]);
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused() {
        let f = Fixture::new(&[]).await;
        f.store.unwatch_repo(f.repo).await.unwrap();

        let err = f.reanchor(&"1".repeat(40)).await.unwrap_err();

        assert_eq!(err.kind, "not_watched");
    }
}
