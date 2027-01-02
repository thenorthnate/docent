//! Whether PRs are open, closed or merged.

use super::by_number::{self, Ask};
use crate::{ConnectError, Host, PullRef, PullState, Token};

/// PRs per query.
const MAX_PULLS: usize = 100;

#[derive(serde::Deserialize)]
struct Pull {
    state: String,
}

fn state(state: &str) -> Option<PullState> {
    match state {
        "OPEN" => Some(PullState::Open),
        "CLOSED" => Some(PullState::Closed),
        "MERGED" => Some(PullState::Merged),
        // A state GitHub adds later says nothing Docent can act on.
        _ => None,
    }
}

/// The states of `pulls`, all on `host`, in the order given. Any query that
/// fails fails the lot, so a failure never passes for an answer.
pub(crate) async fn pull_states(
    host: &Host,
    api_base: &str,
    token: &Token,
    pulls: &[&PullRef],
) -> Result<Vec<(PullRef, PullState)>, ConnectError> {
    let ask = Ask {
        batch: MAX_PULLS,
        login: None,
        what: "the PRs' states",
    };
    let found: Vec<(&PullRef, Pull)> =
        by_number::pulls(host, api_base, token, pulls, ask, |_| "state").await?;
    Ok(found
        .into_iter()
        .filter_map(|(pull, answer)| Some((pull.clone(), state(&answer.state)?)))
        .collect())
}
