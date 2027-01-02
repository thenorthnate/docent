//! Deleting transcripts (PLAN §5.6): once they expire, with their PR's
//! worktree, or all at once. Every delete works down from a handle on
//! Docent's transcripts folder and follows no link below it, so it can't be
//! led to the user's own files.

use std::fs::{File, TryLockError};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use docent_store::{RepoId, Store};
use rustix::fs::{AtFlags, Dir, Mode, OFlags, openat, unlinkat};
use rustix::io::Errno;

use super::{Run, RunState, Transcripts, lock};
use crate::command_error::CommandError;

/// The transcripts to delete.
#[derive(Clone, Copy)]
enum Which {
    All,
    Pr(RepoId, u64),
    /// Those of runs that started by then, in milliseconds since 1970.
    StartedBy(u64),
}

/// None of these deletes the transcript of a run in progress. One that can't
/// be deleted doesn't stop the rest; the first such error is returned.
impl Transcripts {
    /// Deletes every transcript.
    pub fn clear(&self) -> io::Result<()> {
        self.delete(Which::All)
    }

    /// Deletes the transcripts of PR `number`.
    pub fn delete_pr(&self, repo: RepoId, number: u64) -> io::Result<()> {
        self.delete(Which::Pr(repo, number))
    }

    /// Deletes the transcripts of runs that started `days` or more before
    /// `now`.
    pub fn delete_expired(&self, days: u32, now: SystemTime) -> io::Result<()> {
        let kept_for = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
        let started_by = now
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|now| now.checked_sub(kept_for))
            .and_then(|by| u64::try_from(by.as_millis()).ok());
        match started_by {
            Some(by) => self.delete(Which::StartedBy(by)),
            // The clock is wrong, so nothing can be said to have expired.
            None => Ok(()),
        }
    }

    fn delete(&self, which: Which) -> io::Result<()> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        // As with worktrees, only this folder itself may be reached through
        // a link.
        let root = match rustix::fs::open(&self.root, flags, Mode::empty()) {
            Err(Errno::NOENT) => return Ok(()),
            root => root.map_err(|err| at(&self.root, err))?,
        };
        let mut failed = Vec::new();
        for (name, repo) in names(
            &root,
            &self.root,
            |name| name.parse().ok(),
            RepoId::to_string,
        )? {
            if matches!(which, Which::Pr(only, _) if only != repo) {
                continue;
            }
            if let Err(err) = self.delete_in_repo(&root, &name, repo, which, &mut failed) {
                failed.push(err);
            }
        }
        failed.into_iter().next().map_or(Ok(()), Err)
    }

    fn delete_in_repo(
        &self,
        root: &OwnedFd,
        name: &str,
        repo: RepoId,
        which: Which,
        failed: &mut Vec<io::Error>,
    ) -> io::Result<()> {
        let path = self.root.join(name);
        let Some(folder) = open_dir_at(root, name, &path)? else {
            return Ok(());
        };
        let number = |name: &str| name.strip_prefix("pr-")?.parse().ok();
        for (name, number) in names(&folder, &path, number, |number: &u64| {
            format!("pr-{number}")
        })? {
            if matches!(which, Which::Pr(_, only) if only != number) {
                continue;
            }
            if let Err(err) = self.delete_in_pr(&folder, &name, repo, number, which, failed) {
                failed.push(err);
            }
        }
        self.remove_if_empty(root, name, &path)
    }

    fn delete_in_pr(
        &self,
        parent: &OwnedFd,
        name: &str,
        repo: RepoId,
        number: u64,
        which: Which,
        failed: &mut Vec<io::Error>,
    ) -> io::Result<()> {
        let path = self.folder(repo, number);
        let Some(folder) = open_dir_at(parent, name, &path)? else {
            return Ok(());
        };
        let id = |name: &str| name.strip_suffix(".jsonl")?.parse().ok();
        for (name, id) in names(&folder, &path, id, |id: &u64| format!("{id}.jsonl"))? {
            if matches!(which, Which::StartedBy(by) if id > by) {
                continue;
            }
            let file = self.file(repo, number, id);
            // Held over the delete, so that a run can't start in between.
            let mut known = lock(&self.known);
            let running = |run: &Run| run.state == RunState::Running;
            if known.get(&file).is_some_and(running) || is_locked(&folder, &name) {
                continue;
            }
            match unlinkat(&folder, &*name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => drop(known.remove(&file)),
                Err(err) => failed.push(at(&file, err)),
            }
        }
        self.remove_if_empty(parent, name, &path)
    }

    /// Removes folder `name` in `parent` unless something is left in it.
    fn remove_if_empty(&self, parent: &OwnedFd, name: &str, path: &Path) -> io::Result<()> {
        // A run that is starting makes its folder and file under this lock.
        let _starting = lock(&self.known);
        match unlinkat(parent, name, AtFlags::REMOVEDIR) {
            Ok(()) | Err(Errno::NOENT | Errno::NOTEMPTY | Errno::EXIST) => Ok(()),
            Err(err) => Err(at(path, err)),
        }
    }
}

/// Deletes the transcripts older than the user keeps them for.
pub async fn expire(store: &Store, transcripts: &Transcripts) -> Result<(), CommandError> {
    let days = store.transcript_days().await?;
    let transcripts = transcripts.clone();
    deleting(move || transcripts.delete_expired(days, SystemTime::now())).await
}

/// Deletes every transcript, except those of runs in progress.
pub async fn clear_all(transcripts: &Transcripts) -> Result<(), CommandError> {
    let transcripts = transcripts.clone();
    deleting(move || transcripts.clear()).await
}

/// Deletes the transcripts of PR `number`, whose worktree is gone. What can't
/// be deleted is logged, and left to expire.
pub async fn delete_with_worktree(transcripts: &Transcripts, repo: RepoId, number: u64) {
    let transcripts = transcripts.clone();
    if let Err(err) = deleting(move || transcripts.delete_pr(repo, number)).await {
        eprintln!("PR {number} of repo {repo}: {}", err.message);
    }
}

/// Runs `delete` off the async threads.
async fn deleting(
    delete: impl FnOnce() -> io::Result<()> + Send + 'static,
) -> Result<(), CommandError> {
    let deleted = tauri::async_runtime::spawn_blocking(delete).await;
    let deleted = deleted.map_err(|err| err.to_string());
    deleted
        .and_then(|deleted| deleted.map_err(|err| err.to_string()))
        .map_err(|err| CommandError {
            kind: "transcripts_not_deleted",
            message: format!("Docent couldn't delete every transcript: {err}"),
        })
}

/// Opens folder `name` in `parent`, failing if it is a link. `None` if
/// another delete got there first.
fn open_dir_at(parent: impl AsFd, name: &str, path: &Path) -> io::Result<Option<OwnedFd>> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    match openat(parent, name, flags, Mode::empty()) {
        Err(Errno::NOENT) => Ok(None),
        folder => folder.map(Some).map_err(|err| at(path, err)),
    }
}

/// Whether another Docent is writing transcript `name` in `folder`: its
/// [`super::Recorder`] holds a lock on it.
fn is_locked(folder: &OwnedFd, name: &str) -> bool {
    // Not waiting, in case it is something other than a file.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    openat(folder, name, flags, Mode::empty())
        .is_ok_and(|file| matches!(File::from(file).try_lock(), Err(TryLockError::WouldBlock)))
}

/// The names in `folder` that Docent would have written, with what each
/// stands for: those that `parse` reads and `write` gives back unchanged.
fn names<T>(
    folder: &OwnedFd,
    path: &Path,
    parse: impl Fn(&str) -> Option<T>,
    write: impl Fn(&T) -> String,
) -> io::Result<Vec<(String, T)>> {
    let mut found = Vec::new();
    for entry in Dir::read_from(folder).map_err(|err| at(path, err))? {
        let entry = entry.map_err(|err| at(path, err))?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if let Some(meaning) = parse(name).filter(|meaning| write(meaning) == name) {
            found.push((name.to_string(), meaning));
        }
    }
    Ok(found)
}

/// `err`, saying what it happened to.
fn at(path: &Path, err: Errno) -> io::Error {
    let err = io::Error::from(err);
    io::Error::new(err.kind(), format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcripts::{Known, RunState};
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;

    const DAY: u64 = 24 * 60 * 60 * 1000;

    struct Fixture {
        dir: tempfile::TempDir,
        transcripts: Transcripts,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let transcripts = Transcripts::new(dir.path().join("transcripts"), Known::default());
            Self { dir, transcripts }
        }

        /// A finished run's file, as an earlier launch left it.
        fn old(&self, repo: RepoId, number: u64, id: u64) -> PathBuf {
            let file = self.transcripts.file(repo, number, id);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "{}\n").unwrap();
            file
        }

        /// A folder of the user's, laid out like `repo`'s transcripts.
        fn mine(&self) -> PathBuf {
            let mine = self.dir.path().join("mine");
            std::fs::create_dir_all(mine.join("pr-7")).unwrap();
            std::fs::write(mine.join("pr-7/1.jsonl"), "keep").unwrap();
            std::fs::write(mine.join("1.jsonl"), "keep").unwrap();
            mine
        }

        fn assert_mine_kept(&self) {
            for file in ["pr-7/1.jsonl", "1.jsonl"] {
                let kept = std::fs::read(self.dir.path().join("mine").join(file));
                assert_eq!(kept.unwrap(), b"keep", "{file}");
            }
        }

        /// Everything that deletes, each of which would take run 1 of PR 7.
        fn delete_every_way(&self) -> [std::io::Result<()>; 3] {
            [
                self.transcripts.delete_pr(3, 7),
                self.transcripts.delete_expired(30, SystemTime::now()),
                self.transcripts.clear(),
            ]
        }
    }

    fn time(millis: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(millis)
    }

    #[test]
    fn a_transcript_expires_when_it_is_that_many_days_old() {
        let f = Fixture::new();
        let now = 100 * DAY;
        let expired = [f.old(3, 7, 70 * DAY), f.old(4, 8, 1)];
        let kept = [
            f.old(3, 7, 70 * DAY + 1),
            f.old(3, 9, now),
            f.old(3, 9, now + DAY),
        ];

        f.transcripts.delete_expired(30, time(now)).unwrap();

        assert!(expired.iter().all(|file| !file.exists()));
        assert!(kept.iter().all(|file| file.exists()));
        f.transcripts.delete_expired(1, time(now)).unwrap();
        assert!(!kept[0].exists() && kept[1].exists());
    }

    /// The clock can't be trusted to be past 1970 by that much.
    #[test]
    fn nothing_expires_when_the_clock_is_wrong() {
        let f = Fixture::new();
        let file = f.old(3, 7, 0);

        f.transcripts.delete_expired(30, time(DAY)).unwrap();
        f.transcripts
            .delete_expired(30, UNIX_EPOCH - Duration::from_secs(1))
            .unwrap();

        assert!(file.exists());
    }

    #[test]
    fn deleting_a_prs_transcripts_leaves_other_prs() {
        let f = Fixture::new();
        let gone = [f.old(3, 7, 1), f.old(3, 7, 2)];
        // Each shares something with PR 7 of repo 3.
        let kept = [f.old(3, 8, 1), f.old(4, 7, 1), f.old(3, 77, 1)];

        f.transcripts.delete_pr(3, 7).unwrap();

        assert!(gone.iter().all(|file| !file.exists()));
        assert!(kept.iter().all(|file| file.exists()));
        assert!(!gone[0].parent().unwrap().exists(), "an empty folder stays");
    }

    #[test]
    fn clearing_deletes_every_transcript_and_its_folders() {
        let f = Fixture::new();
        f.old(3, 7, 1);
        f.old(4, 8, 2);
        let run = f.transcripts.start(3, 7, "Explain a.rs", "Mock", "Why?");
        run.unwrap().end(RunState::Finished, None);

        f.transcripts.clear().unwrap();

        assert!(f.transcripts.list(3, 7).unwrap().is_empty());
        let left = std::fs::read_dir(f.dir.path().join("transcripts")).unwrap();
        assert_eq!(left.count(), 0);
        let after = f.transcripts.start(3, 7, "Explain a.rs", "Mock", "Why?");
        after.expect("a run can start after");
    }

    #[test]
    fn with_no_transcripts_there_is_nothing_to_delete() {
        for done in Fixture::new().delete_every_way() {
            done.unwrap();
        }
    }

    /// The denial: the run's record would be lost while it is still acting.
    #[test]
    fn a_run_in_progress_keeps_its_transcript_until_it_ends() {
        let f = Fixture::new();
        let done = f.old(3, 7, 1);
        let run = f
            .transcripts
            .start(3, 7, "Explain a.rs", "Mock", "Why?")
            .unwrap();
        let id = f.transcripts.list(3, 7).unwrap()[0].id;
        let later = time(id + 31 * DAY);

        f.transcripts.clear().unwrap();
        f.transcripts.delete_pr(3, 7).unwrap();
        f.transcripts.delete_expired(30, later).unwrap();

        assert!(!done.exists());
        assert_eq!(
            f.transcripts.list(3, 7).unwrap()[0].state,
            RunState::Running
        );
        run.end(RunState::Finished, None);
        assert_eq!(f.transcripts.read(3, 7, id).unwrap().len(), 2);
        f.transcripts.clear().unwrap();
        assert!(f.transcripts.list(3, 7).unwrap().is_empty());
    }

    /// The denial: two Docents share the folder, as `just dev` and the
    /// installed app do, and only one knows that the run is in progress.
    #[test]
    fn a_run_in_progress_in_another_docent_keeps_its_transcript() {
        let f = Fixture::new();
        let run = f
            .transcripts
            .start(3, 7, "Explain a.rs", "Mock", "Why?")
            .unwrap();
        let other = Transcripts::new(f.dir.path().join("transcripts"), Known::default());

        other.clear().unwrap();

        assert_eq!(f.transcripts.list(3, 7).unwrap().len(), 1);
        run.end(RunState::Finished, None);
        other.clear().unwrap();
        assert!(other.list(3, 7).unwrap().is_empty());
    }

    /// An eviction can delete a PR's folder while Clear all is on its way.
    #[test]
    fn deletes_that_overlap_all_succeed() {
        let f = Fixture::new();
        for _ in 0..50 {
            for number in 0..50 {
                f.old(3, number, 1);
            }
            std::thread::scope(|scope| {
                let clears = [(); 4].map(|()| scope.spawn(|| f.transcripts.clear()));
                for clear in clears {
                    clear.join().unwrap().unwrap();
                }
            });
            assert!(f.transcripts.list(3, 7).unwrap().is_empty());
        }
    }

    /// The denial: the repo's folder leads to the user's files.
    #[test]
    fn a_repos_folder_that_is_a_link_is_not_followed() {
        let f = Fixture::new();
        let other = f.old(4, 8, 1);
        symlink(f.mine(), f.dir.path().join("transcripts/3")).unwrap();

        for done in f.delete_every_way() {
            done.expect_err("says so");
        }

        f.assert_mine_kept();
        assert!(!other.exists(), "the rest still go");
    }

    /// The denial: the PR's folder leads to the user's files.
    #[test]
    fn a_prs_folder_that_is_a_link_is_not_followed() {
        let f = Fixture::new();
        let other = f.old(3, 8, 1);
        symlink(f.mine(), f.dir.path().join("transcripts/3/pr-7")).unwrap();

        for done in f.delete_every_way() {
            done.expect_err("says so");
        }

        f.assert_mine_kept();
        assert!(!other.exists(), "the rest still go");
    }

    /// The denial: a transcript that is a link goes, not what it points to.
    #[test]
    fn a_transcript_that_is_a_link_goes_without_its_target() {
        let f = Fixture::new();
        for delete in 0..3 {
            let link = f.old(3, 7, 1);
            std::fs::remove_file(&link).unwrap();
            symlink(f.mine().join("1.jsonl"), &link).unwrap();

            match delete {
                0 => f.transcripts.delete_pr(3, 7),
                1 => f.transcripts.delete_expired(30, SystemTime::now()),
                _ => f.transcripts.clear(),
            }
            .unwrap();

            assert!(!link.is_symlink());
            f.assert_mine_kept();
        }
    }

    /// The denial: only names Docent gives its own files are deleted.
    #[test]
    fn files_docent_did_not_write_stay() {
        let f = Fixture::new();
        let run = f.old(3, 7, 1);
        let root = f.dir.path().join("transcripts");
        let strangers = [
            "notes.jsonl",
            "1.jsonl",
            "3/1.jsonl",
            "3/pr-7/notes",
            "3/pr-7/1.txt",
            "3/pr-7/01.jsonl",
            "3/pr-7/+1.jsonl",
            "3/pr-07/1.jsonl",
            "3/7/1.jsonl",
            "03/pr-7/1.jsonl",
            "mine/pr-7/1.jsonl",
        ]
        .map(|name| root.join(name));
        for file in &strangers {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "keep").unwrap();
        }

        for done in f.delete_every_way() {
            done.unwrap();
        }

        assert!(!run.exists());
        for file in &strangers {
            assert!(file.exists(), "{}", file.display());
        }
    }

    #[test]
    fn one_that_cannot_be_deleted_does_not_stop_the_rest() {
        let f = Fixture::new();
        let stuck = f.transcripts.file(3, 7, 1);
        std::fs::create_dir_all(&stuck).unwrap();
        let others = [f.old(3, 7, 2), f.old(3, 8, 1), f.old(4, 7, 1)];

        let err = f.transcripts.clear().unwrap_err();

        assert!(err.to_string().contains("pr-7/1.jsonl"), "{err}");
        assert!(others.iter().all(|file| !file.exists()));
    }

    /// At startup, with the user's number of days.
    #[tokio::test]
    async fn startup_deletes_what_is_older_than_the_days_chosen() {
        let f = Fixture::new();
        let store = Store::open_in_memory().await.unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let now = u64::try_from(now.as_millis()).unwrap();
        let days_old = |days: u64| f.old(3, 7, now - days * DAY);
        let (older, old, new) = (days_old(31), days_old(8), days_old(6));

        expire(&store, &f.transcripts).await.unwrap();
        assert!(!older.exists() && old.exists() && new.exists());

        store.set_transcript_days(7).await.unwrap();
        assert!(old.exists(), "only at the next start");
        expire(&store, &f.transcripts).await.unwrap();
        assert!(!old.exists() && new.exists());
    }

    /// The denial: without knowing how long to keep them, all are kept.
    #[tokio::test]
    async fn startup_deletes_nothing_if_the_days_cannot_be_read() {
        let f = Fixture::new();
        let store = Store::open_in_memory().await.unwrap();
        let file = f.old(3, 7, 1);
        store.clone().close().await;

        expire(&store, &f.transcripts).await.unwrap_err();

        assert!(file.exists());
    }

    #[tokio::test]
    async fn clearing_says_what_could_not_be_deleted() {
        let f = Fixture::new();
        f.old(3, 7, 1);
        clear_all(&f.transcripts).await.unwrap();
        assert!(f.transcripts.list(3, 7).unwrap().is_empty());
        std::fs::create_dir_all(f.transcripts.file(3, 7, 1)).unwrap();

        let err = clear_all(&f.transcripts).await.unwrap_err();

        assert_eq!(err.kind, "transcripts_not_deleted");
        assert!(err.message.contains("pr-7/1.jsonl"), "{}", err.message);
    }
}
