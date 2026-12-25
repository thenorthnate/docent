//! The one fixed, read-only policy for an agent's permission requests
//! (PLAN §5.6). Reading or searching the PR's worktree is allowed; anything
//! else is refused, including whatever the policy doesn't recognise. An
//! agent's lockdown can refuse everything instead.

use std::path::Path;

use agent_client_protocol::v1::schema::{
    PermissionOptionKind, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, ToolCallUpdateFields, ToolKind,
};

/// Docent's answer to `request` from an agent running in `worktree`, and
/// whether it allows it. Nothing is allowed unless `may_allow`. An allowed
/// request is allowed once, never always, so the agent asks again next time.
pub(crate) fn answer(
    request: &RequestPermissionRequest,
    worktree: &Path,
    may_allow: bool,
) -> (RequestPermissionResponse, bool) {
    let allowed = may_allow && allows(&request.tool_call.fields, worktree);
    let wanted = if allowed {
        PermissionOptionKind::AllowOnce
    } else {
        PermissionOptionKind::RejectOnce
    };
    let option = request.options.iter().find(|option| option.kind == wanted);
    // `Cancelled` picks none of the options the agent offers.
    let outcome = option.map_or(RequestPermissionOutcome::Cancelled, |option| {
        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option.option_id.clone()))
    });
    (
        RequestPermissionResponse::new(outcome),
        option.is_some() && allowed,
    )
}

/// Whether the policy allows the tool call: a read or search, not of an MCP
/// tool, naming only places inside `worktree`. The agent describes the call,
/// so anything it leaves out counts against it.
fn allows(call: &ToolCallUpdateFields, worktree: &Path) -> bool {
    let reads = matches!(call.kind, Some(ToolKind::Read | ToolKind::Search));
    let mcp = call
        .name
        .as_deref()
        .is_some_and(|name| name.starts_with("mcp__"));
    let locations = call.locations.as_deref().unwrap_or_default();
    reads && !mcp && !locations.is_empty() && locations.iter().all(|at| inside(&at.path, worktree))
}

/// Whether `path` is in `worktree` once links are followed. A path that
/// doesn't exist, or is relative, can't be checked, so it isn't.
fn inside(path: &Path, worktree: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    match (path.canonicalize(), worktree.canonicalize()) {
        (Ok(path), Ok(worktree)) => path.starts_with(worktree),
        _ => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use agent_client_protocol::v1::schema::{PermissionOption, ToolCallLocation, ToolCallUpdate};
    use std::path::PathBuf;

    /// A PR's worktree with one file in it, and a secret outside it.
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("worktree")).unwrap();
            std::fs::write(dir.path().join("worktree/main.rs"), "fn main() {}").unwrap();
            std::fs::write(dir.path().join("secret"), "token").unwrap();
            Self { dir }
        }

        fn worktree(&self) -> PathBuf {
            self.dir.path().join("worktree")
        }

        fn outside(&self) -> PathBuf {
            self.dir.path().join("secret")
        }

        /// What Docent picks for a request of `kind` at `paths`, with the
        /// agent offering every option.
        fn picks(&self, kind: Option<ToolKind>, paths: &[PathBuf]) -> Option<&'static str> {
            self.picks_named(kind, None, paths)
        }

        fn picks_named(
            &self,
            kind: Option<ToolKind>,
            name: Option<&str>,
            paths: &[PathBuf],
        ) -> Option<&'static str> {
            let mut fields = ToolCallUpdateFields::default();
            fields.kind = kind;
            fields.name = name.map(Into::into);
            fields.locations = (!paths.is_empty()).then(|| {
                paths
                    .iter()
                    .map(|path| ToolCallLocation::new(path.clone()))
                    .collect()
            });
            let request = RequestPermissionRequest::new(
                "s1",
                ToolCallUpdate::new("t1", fields),
                every_option(),
            );
            picked(&answer(&request, &self.worktree(), true))
        }
    }

    fn every_option() -> Vec<PermissionOption> {
        use PermissionOptionKind::*;
        [
            ("always", AllowAlways),
            ("once", AllowOnce),
            ("reject-always", RejectAlways),
            ("reject", RejectOnce),
        ]
        .into_iter()
        .map(|(id, kind)| PermissionOption::new(id, id, kind))
        .collect()
    }

    /// The option picked, or `None` for `cancelled`. Checks that the answer
    /// says whether it allowed.
    fn picked((response, allowed): &(RequestPermissionResponse, bool)) -> Option<&'static str> {
        let picked = match &response.outcome {
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome { option_id, .. }) => {
                match &*option_id.0 {
                    "once" => Some("once"),
                    "reject" => Some("reject"),
                    other => panic!("picked {other}"),
                }
            }
            _ => None,
        };
        assert_eq!(*allowed, picked == Some("once"), "{response:?}");
        picked
    }

    #[test]
    fn reading_or_searching_inside_the_worktree_is_allowed_once() {
        let f = Fixture::new();
        let file = f.worktree().join("main.rs");

        assert_eq!(
            f.picks(Some(ToolKind::Read), std::slice::from_ref(&file)),
            Some("once")
        );
        assert_eq!(
            f.picks(Some(ToolKind::Search), &[f.worktree()]),
            Some("once")
        );
    }

    #[test]
    fn writing_running_fetching_and_changing_mode_are_refused() {
        let f = Fixture::new();
        let file = f.worktree().join("main.rs");

        for kind in [
            ToolKind::Edit,
            ToolKind::Delete,
            ToolKind::Move,
            ToolKind::Execute,
            ToolKind::Fetch,
            ToolKind::SwitchMode,
            ToolKind::Think,
            ToolKind::Other,
        ] {
            assert_eq!(
                f.picks(Some(kind), std::slice::from_ref(&file)),
                Some("reject"),
                "{kind:?}"
            );
        }
    }

    /// An unknown kind is read as `other`; no kind at all is unrecognised.
    #[test]
    fn a_request_the_policy_does_not_recognise_is_refused() {
        let f = Fixture::new();
        let file = f.worktree().join("main.rs");

        assert_eq!(f.picks(None, &[file]), Some("reject"));
        assert_eq!(
            f.picks(Some(ToolKind::Read), &[]),
            Some("reject"),
            "no location"
        );
    }

    #[test]
    fn an_mcp_tool_is_refused_even_if_it_says_it_reads() {
        let f = Fixture::new();
        let file = f.worktree().join("main.rs");

        let picked = f.picks_named(Some(ToolKind::Read), Some("mcp__jira__get_issue"), &[file]);

        assert_eq!(picked, Some("reject"));
    }

    #[test]
    fn reading_outside_the_worktree_is_refused() {
        let f = Fixture::new();
        let inside = f.worktree().join("main.rs");
        let climbing = f.worktree().join("../secret");

        for paths in [
            vec![f.outside()],
            vec![climbing],
            vec![inside, f.outside()],
            vec![PathBuf::from("main.rs")],
            vec![f.worktree().join("missing.rs")],
        ] {
            assert_eq!(
                f.picks(Some(ToolKind::Read), &paths),
                Some("reject"),
                "{paths:?}"
            );
        }
    }

    /// The PR can add a link that points out of the worktree.
    #[test]
    fn reading_through_a_link_out_of_the_worktree_is_refused() {
        let f = Fixture::new();
        let link = f.worktree().join("innocent.rs");
        std::os::unix::fs::symlink(f.outside(), &link).unwrap();

        assert_eq!(f.picks(Some(ToolKind::Read), &[link]), Some("reject"));
    }

    #[test]
    fn with_no_option_to_pick_the_request_is_cancelled() {
        let f = Fixture::new();
        let mut fields = ToolCallUpdateFields::default();
        fields.kind = Some(ToolKind::Execute);
        let only_allow = vec![PermissionOption::new(
            "once",
            "once",
            PermissionOptionKind::AllowOnce,
        )];
        let request =
            RequestPermissionRequest::new("s1", ToolCallUpdate::new("t1", fields), only_allow);

        assert_eq!(picked(&answer(&request, &f.worktree(), true)), None);

        let mut fields = ToolCallUpdateFields::default();
        fields.kind = Some(ToolKind::Read);
        fields.locations = Some(vec![ToolCallLocation::new(f.worktree().join("main.rs"))]);
        let only_always = vec![PermissionOption::new(
            "always",
            "always",
            PermissionOptionKind::AllowAlways,
        )];
        let request =
            RequestPermissionRequest::new("s1", ToolCallUpdate::new("t1", fields), only_always);
        let (response, allowed) = answer(&request, &f.worktree(), true);
        assert!(!allowed, "never allows for always");
        assert_eq!(response.outcome, RequestPermissionOutcome::Cancelled);
    }
}
