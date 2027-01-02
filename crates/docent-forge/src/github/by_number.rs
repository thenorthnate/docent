//! GraphQL queries over PRs by repo and number, in batches, each repo under
//! its own alias.

use std::collections::{BTreeMap, HashMap};

use serde::de::DeserializeOwned;

use super::{client, graphql_base};
use crate::{ConnectError, Host, PullRef, Token};

/// What to ask about each PR.
pub(crate) struct Ask<'a> {
    /// PRs per query, to keep each inside GitHub's limits.
    pub(crate) batch: usize,
    /// The user's login, for fields that take `$login`.
    pub(crate) login: Option<&'a str>,
    /// What the query is for, to name in an error: "the PRs' states".
    pub(crate) what: &'static str,
}

/// A repo's owner and name, and its PRs with the fields to ask of each.
type RepoAsk<'a> = ((&'a str, &'a str), Vec<(u64, &'static str)>);

/// The query for `repos`. Repo `i` is aliased `r{i}` and named by the
/// variables `o{i}` and `n{i}`, so its owner and name never enter the query
/// text; PR numbers are integers, and the fields are fixed, so they can.
fn query(repos: &[RepoAsk], login: bool) -> String {
    let mut params = Vec::new();
    if login {
        params.push("$login: String!".to_string());
    }
    let mut body = String::new();
    for (i, (_, pulls)) in repos.iter().enumerate() {
        params.push(format!("$o{i}: String!, $n{i}: String!"));
        body.push_str(&format!("r{i}: repository(owner: $o{i}, name: $n{i}) {{ "));
        for (number, fields) in pulls {
            body.push_str(&format!(
                "p{number}: pullRequest(number: {number}) {{ {fields} }} "
            ));
        }
        body.push_str("} ");
    }
    format!("query({}) {{ {body}}}", params.join(", "))
}

#[derive(serde::Serialize)]
struct Request<'a> {
    query: String,
    variables: HashMap<String, &'a str>,
}

/// A repo's PRs by alias. A PR GitHub couldn't resolve is `null`.
type RepoPulls<P> = HashMap<String, Option<P>>;

#[derive(serde::Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Response<P> {
    /// `null` when the whole query failed. A repo or PR GitHub couldn't
    /// resolve is `null` under its alias.
    data: Option<HashMap<String, Option<RepoPulls<P>>>>,
}

/// What GitHub says about each of `pulls`, all on `host`, asking `fields` of
/// each, in the order given. One it couldn't resolve is left out. Any query
/// that fails fails the lot, so a failure never passes for an answer.
pub(crate) async fn pulls<'p, P: DeserializeOwned>(
    host: &Host,
    api_base: &str,
    token: &Token,
    pulls: &[&'p PullRef],
    ask: Ask<'_>,
    fields: impl Fn(&PullRef) -> &'static str,
) -> Result<Vec<(&'p PullRef, P)>, ConnectError> {
    let client = client(host, graphql_base(api_base), token)?;
    let mut found = Vec::new();
    for batch in pulls.chunks(ask.batch) {
        let mut by_repo: BTreeMap<(&str, &str), Vec<(u64, &'static str)>> = BTreeMap::new();
        for pull in batch {
            by_repo
                .entry((&pull.owner, &pull.repo))
                .or_default()
                .push((pull.number, fields(pull)));
        }
        let repos: Vec<RepoAsk> = by_repo.into_iter().collect();
        let mut variables = HashMap::new();
        if let Some(login) = ask.login {
            variables.insert("login".to_string(), login);
        }
        for (i, ((owner, name), _)) in repos.iter().enumerate() {
            variables.insert(format!("o{i}"), *owner);
            variables.insert(format!("n{i}"), *name);
        }
        let request = Request {
            query: query(&repos, ask.login.is_some()),
            variables,
        };
        let response: Response<P> = client
            .post("/graphql", Some(&request))
            .await
            .map_err(|err| super::api_error(host, err).into_connect(host))?;
        let Some(mut data) = response.data else {
            return Err(ConnectError::Unreachable {
                host: host.as_str().to_string(),
                reason: format!("GitHub answered without {}", ask.what),
            });
        };
        // Only the aliases Docent asked for are read, so nothing else in the
        // answer can name a PR.
        for pull in batch {
            let repo = repos
                .iter()
                .position(|(name, _)| *name == (pull.owner.as_str(), pull.repo.as_str()))
                .and_then(|i| data.get_mut(&format!("r{i}")));
            if let Some(Some(repo)) = repo
                && let Some(Some(node)) = repo.remove(&format!("p{}", pull.number))
            {
                found.push((*pull, node));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_and_names_go_in_variables_and_numbers_in_the_query() {
        let repos = [
            (("evil\") {", "x"), vec![(1, "state"), (22, "id")]),
            (("a", "b"), vec![(3, "state")]),
        ];

        assert_eq!(
            query(&repos, false),
            "query($o0: String!, $n0: String!, $o1: String!, $n1: String!) { \
             r0: repository(owner: $o0, name: $n0) { \
             p1: pullRequest(number: 1) { state } p22: pullRequest(number: 22) { id } } \
             r1: repository(owner: $o1, name: $n1) { p3: pullRequest(number: 3) { state } } }"
        );
        assert!(query(&repos, true).starts_with("query($login: String!, $o0: String!"));
    }
}
