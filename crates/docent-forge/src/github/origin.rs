//! Which repo a PR is in, and whether its branch is in that repo too: one
//! small GraphQL query, so it can be asked again whenever trust is decided.

use serde::Deserialize;

use super::overview::query_pull;
use super::{ApiError, RepoName};
use crate::{HeadRepo, Host, PullOrigin, Token};

const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    isCrossRepository baseRepository { id } headRepository { id } headRefName } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    is_cross_repository: Option<bool>,
    base_repository: Repo,
    /// `null` when it was deleted, or the token can't see it.
    head_repository: Option<Repo>,
    head_ref_name: String,
}

#[derive(Deserialize)]
struct Repo {
    id: String,
}

/// Which repo PR `number` in `repo` is in, and which its branch is in.
pub(crate) async fn pull_origin(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
) -> Result<PullOrigin, ApiError> {
    let pull: PullNode = query_pull(host, api_base, token, QUERY, repo, number).await?;
    let repo_id = pull.base_repository.id;
    let head_repo = match (pull.is_cross_repository, pull.head_repository) {
        (Some(false), Some(head)) if head.id == repo_id => HeadRepo::Same,
        (Some(true), Some(_)) => HeadRepo::Fork,
        _ => HeadRepo::Unknown,
    };
    Ok(PullOrigin {
        repo_id,
        head_repo,
        branch: pull.head_ref_name,
    })
}
