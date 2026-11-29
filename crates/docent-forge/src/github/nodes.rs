//! GraphQL queries over PRs by node ID, in batches of 100.

use serde::de::{DeserializeOwned, IgnoredAny};
use tokio::time::Instant;

use super::{client, graphql_base};
use crate::{Host, Token};

/// GraphQL's `nodes` takes at most 100 IDs.
const MAX_NODE_IDS: usize = 100;

#[derive(serde::Serialize)]
struct Request<'a> {
    query: &'static str,
    variables: Variables<'a>,
}

#[derive(serde::Serialize)]
struct Variables<'a> {
    ids: &'a [&'a str],
    /// The user's login, for queries that take `$login`.
    #[serde(skip_serializing_if = "Option::is_none")]
    login: Option<&'a str>,
}

#[derive(serde::Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Response<P> {
    /// `null` when the whole query failed.
    data: Option<Data<P>>,
}

#[derive(serde::Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Data<P> {
    /// `null` for an ID GitHub couldn't resolve.
    nodes: Vec<Option<Node<P>>>,
}

/// A node that is a PR, or anything else, which is skipped.
#[derive(serde::Deserialize)]
#[serde(untagged, bound = "P: DeserializeOwned")]
enum Node<P> {
    Pull(Box<P>),
    Other(IgnoredAny),
}

/// A GraphQL connection's `nodes`.
#[derive(serde::Deserialize)]
pub(crate) struct Nodes<T> {
    pub(crate) nodes: Vec<T>,
}

/// The PR nodes `query` returns for `ids`, with `$login` set to `login` if
/// given, until `deadline`. The first batch that fails ends the fetch, since
/// later ones would most likely fail the same way; callers decide what a
/// missing PR means.
pub(crate) async fn pulls<P: DeserializeOwned>(
    host: &Host,
    api_base: &str,
    token: &Token,
    query: &'static str,
    ids: &[&str],
    login: Option<&str>,
    deadline: Instant,
) -> Vec<P> {
    let mut found = Vec::new();
    if ids.is_empty() {
        return found;
    }
    let Ok(client) = client(host, graphql_base(api_base), token) else {
        return found;
    };
    for batch in ids.chunks(MAX_NODE_IDS) {
        let request = Request {
            query,
            variables: Variables { ids: batch, login },
        };
        let answer = tokio::time::timeout_at(
            deadline,
            client.post::<_, Response<P>>("/graphql", Some(&request)),
        )
        .await;
        let Ok(Ok(Response { data: Some(data) })) = answer else {
            break;
        };
        found.extend(
            data.nodes
                .into_iter()
                .flatten()
                .filter_map(|node| match node {
                    Node::Pull(pull) => Some(*pull),
                    Node::Other(_) => None,
                }),
        );
    }
    found
}
