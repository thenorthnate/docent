//! Whether a PR's branch is in the repo itself: one small GraphQL query, so
//! it can be asked again whenever trust is decided.

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::overview::query_pull;
use super::{ApiError, RepoName};
use crate::{HeadRepo, Host, Token};

const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    isCrossRepository headRepository { id } } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    is_cross_repository: Option<bool>,
    /// `null` when it was deleted, or the token can't see it.
    head_repository: Option<IgnoredAny>,
}

/// Which repo the branch of PR `number` in `repo` is in.
pub(crate) async fn head_repo(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
) -> Result<HeadRepo, ApiError> {
    let pull: PullNode = query_pull(host, api_base, token, QUERY, repo, number).await?;
    Ok(match (pull.is_cross_repository, pull.head_repository) {
        (Some(false), Some(_)) => HeadRepo::Same,
        (Some(true), Some(_)) => HeadRepo::Fork,
        (None, _) | (_, None) => HeadRepo::Unknown,
    })
}
