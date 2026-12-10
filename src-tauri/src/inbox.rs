//! The inbox's sections: the forge's searches, kept to watched repos.

use docent_forge::{Forge, Section, SectionPulls};
use docent_store::{Store, WatchedRepo};

use crate::command_error::CommandError;

/// Whether `owner/repo` on `host` is among `watched`.
pub fn is_watched(watched: &[WatchedRepo], host: &str, owner: &str, repo: &str) -> bool {
    find_watched(watched, host, owner, repo).is_some()
}

/// `owner/repo` on `host`, if it is among `watched`. Host names, and GitHub
/// owner and repo names, all ignore case.
pub fn find_watched<'a>(
    watched: &'a [WatchedRepo],
    host: &str,
    owner: &str,
    repo: &str,
) -> Option<&'a WatchedRepo> {
    watched.iter().find(|w| {
        w.host.eq_ignore_ascii_case(host)
            && w.owner.eq_ignore_ascii_case(owner)
            && w.name.eq_ignore_ascii_case(repo)
    })
}

/// The open PRs in each of `sections`, in watched repos only: one answer
/// per section, in order. Sections asked together share the forge's
/// fetches where they can.
pub async fn sections_pulls(
    forge: &impl Forge,
    store: &Store,
    sections: &[Section],
) -> Result<Vec<SectionPulls>, CommandError> {
    let watched = store.watched_repos().await?;
    if watched.is_empty() {
        return Ok(vec![SectionPulls::default(); sections.len()]);
    }
    let moved = crate::waiting::manual_moves(store).await?;
    // A host with nothing watched on it has nothing to miss.
    let has_watched = |host: &str| watched.iter().any(|w| w.host.eq_ignore_ascii_case(host));
    let mut found = forge.search_sections(sections, &moved).await;
    for found in &mut found {
        found
            .pulls
            .retain(|pull| is_watched(&watched, &pull.host, &pull.owner, &pull.repo));
        // RFC 3339 timestamps in UTC sort as text.
        found.pulls.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        found.failures.retain(|failure| has_watched(&failure.host));
        found.incomplete.retain(|host| has_watched(host));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{ConnectError, FakeForge, HostFailure, PullSummary, Section};
    use docent_store::NewRepo;

    /// One section, asked on its own.
    async fn section_pulls(
        forge: &FakeForge,
        store: &Store,
        section: Section,
    ) -> Result<SectionPulls, CommandError> {
        let mut found = sections_pulls(forge, store, &[section]).await?;
        assert_eq!(found.len(), 1, "one answer for one section");
        Ok(found.remove(0))
    }

    async fn watching(repos: &[(&str, &str)]) -> Store {
        let store = Store::open_in_memory().await.expect("store");
        for (host, repo) in repos {
            let (owner, name) = repo.split_once('/').expect("owner/name");
            let account = store.upsert_account(host, "octocat").await.unwrap();
            let repo = NewRepo {
                owner: owner.to_string(),
                name: name.to_string(),
                default_branch: "main".to_string(),
            };
            store.watch_repo(account, &repo).await.unwrap();
        }
        store
    }

    fn pull(host: &str, repo: &str, number: u64, created_at: &str) -> PullSummary {
        let (owner, name) = repo.split_once('/').expect("owner/name");
        PullSummary {
            host: host.to_string(),
            owner: owner.to_string(),
            repo: name.to_string(),
            number,
            title: format!("PR {number}"),
            author: "mona".to_string(),
            created_at: created_at.to_string(),
            body: None,
            details: None,
            updated_since_review: false,
            moved_by_hand: false,
        }
    }

    fn failure(host: &str) -> HostFailure {
        HostFailure {
            host: host.to_string(),
            error: ConnectError::HttpStatus {
                host: host.to_string(),
                status: 503,
            },
        }
    }

    fn forge(pulls: Vec<PullSummary>, failures: Vec<HostFailure>) -> FakeForge {
        FakeForge::with_pulls(SectionPulls {
            pulls,
            failures,
            incomplete: vec![],
        })
    }

    #[tokio::test]
    async fn only_prs_in_watched_repos_are_kept_newest_first() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = forge(
            vec![
                pull(
                    "github.com",
                    "octocat/Hello-World",
                    1,
                    "2026-11-01T00:00:00Z",
                ),
                pull(
                    "github.com",
                    "octocat/Spoon-Knife",
                    2,
                    "2026-11-12T00:00:00Z",
                ),
                pull(
                    "github.com",
                    "octocat/Hello-World",
                    3,
                    "2026-11-10T00:00:00Z",
                ),
            ],
            vec![],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        let numbers: Vec<u64> = found.pulls.iter().map(|p| p.number).collect();
        assert_eq!(numbers, vec![3, 1]);
    }

    #[tokio::test]
    async fn watched_repos_on_several_hosts_are_listed_together() {
        let store = watching(&[
            ("github.com", "octocat/Hello-World"),
            ("GHE.corp.test", "mona/tools"),
        ])
        .await;
        let forge = forge(
            vec![
                pull(
                    "github.com",
                    "octocat/Hello-World",
                    1,
                    "2026-11-01T00:00:00Z",
                ),
                pull("ghe.corp.test", "mona/tools", 2, "2026-11-02T00:00:00Z"),
            ],
            vec![],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        let numbers: Vec<u64> = found.pulls.iter().map(|p| p.number).collect();
        assert_eq!(numbers, vec![2, 1]);
    }

    #[tokio::test]
    async fn repo_names_match_ignoring_case_as_github_does() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = forge(
            vec![pull(
                "github.com",
                "OctoCat/hello-world",
                1,
                "2026-11-01T00:00:00Z",
            )],
            vec![],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        assert_eq!(found.pulls.len(), 1);
    }

    #[tokio::test]
    async fn the_same_repo_name_on_another_host_is_left_out() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = forge(
            vec![pull(
                "ghe.corp.test",
                "octocat/Hello-World",
                1,
                "2026-11-01T00:00:00Z",
            )],
            vec![],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        assert_eq!(found.pulls, vec![]);
    }

    #[tokio::test]
    async fn with_no_watched_repos_the_forge_is_not_asked() {
        let store = watching(&[]).await;
        let forge = forge(
            vec![pull(
                "github.com",
                "octocat/Hello-World",
                1,
                "2026-11-01T00:00:00Z",
            )],
            vec![failure("github.com")],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        assert_eq!(found, SectionPulls::default());
        assert_eq!(forge.asked(), Vec::<Vec<Section>>::new());
    }

    #[tokio::test]
    async fn only_failures_on_hosts_with_watched_repos_are_shown() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = forge(
            vec![],
            vec![failure("github.com"), failure("ghe.corp.test")],
        );

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        assert_eq!(found.failures, vec![failure("github.com")]);
    }

    #[tokio::test]
    async fn only_incomplete_hosts_with_watched_repos_are_shown() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = FakeForge::with_pulls(SectionPulls {
            incomplete: vec!["GitHub.com".to_string(), "ghe.corp.test".to_string()],
            ..SectionPulls::default()
        });

        let found = section_pulls(&forge, &store, Section::ReviewRequested)
            .await
            .unwrap();

        assert_eq!(found.incomplete, vec!["GitHub.com".to_string()]);
    }

    #[tokio::test]
    async fn the_forge_is_given_the_moves_in_watched_repos() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let hello = store
            .watched_repo_named("github.com", "octocat", "Hello-World")
            .await
            .unwrap();
        let head = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";
        store.move_to_waiting(hello.id, 7, head).await.unwrap();
        let forge = forge(vec![], vec![]);

        section_pulls(&forge, &store, Section::WaitingOnAuthor)
            .await
            .unwrap();

        let asked = forge.moves_asked();
        let numbers: Vec<Vec<u64>> = asked
            .iter()
            .map(|moves| moves.iter().map(|m| m.pull.number).collect())
            .collect();
        assert_eq!(numbers, vec![vec![7]]);
        assert_eq!(asked[0][0].head_sha, head);
    }

    #[tokio::test]
    async fn every_section_asks_for_itself_and_keeps_to_watched_repos() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        for asked in [
            Section::ReviewRequested,
            Section::WaitingOnAuthor,
            Section::Assigned,
            Section::Authored,
            Section::Mentioned,
        ] {
            let forge = forge(
                vec![
                    pull(
                        "github.com",
                        "octocat/Hello-World",
                        1,
                        "2026-11-01T00:00:00Z",
                    ),
                    pull(
                        "github.com",
                        "octocat/Spoon-Knife",
                        2,
                        "2026-11-12T00:00:00Z",
                    ),
                ],
                vec![],
            );

            let found = section_pulls(&forge, &store, asked).await.unwrap();

            assert_eq!(forge.asked(), vec![vec![asked]]);
            let numbers: Vec<u64> = found.pulls.iter().map(|p| p.number).collect();
            assert_eq!(numbers, vec![1], "{asked:?}");
        }
    }

    #[tokio::test]
    async fn sections_asked_together_reach_the_forge_together() {
        let store = watching(&[("github.com", "octocat/Hello-World")]).await;
        let forge = forge(
            vec![
                pull(
                    "github.com",
                    "octocat/Spoon-Knife",
                    2,
                    "2026-11-12T00:00:00Z",
                ),
                pull(
                    "github.com",
                    "octocat/Hello-World",
                    1,
                    "2026-11-01T00:00:00Z",
                ),
            ],
            vec![failure("github.com"), failure("ghe.corp.test")],
        );
        let together = [Section::ReviewRequested, Section::WaitingOnAuthor];

        let found = sections_pulls(&forge, &store, &together).await.unwrap();

        assert_eq!(forge.asked(), vec![together.to_vec()]);
        assert_eq!(found.len(), 2);
        for group in found {
            let numbers: Vec<u64> = group.pulls.iter().map(|p| p.number).collect();
            assert_eq!(numbers, vec![1]);
            assert_eq!(group.failures, vec![failure("github.com")]);
        }
    }
}
