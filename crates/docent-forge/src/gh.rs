use std::ffi::OsString;
use std::io::ErrorKind;
use std::process::{Output, Stdio};

use tokio::process::Command;

use crate::{ConnectError, Host, Token};

/// The user's GitHub CLI. This module is the only place Docent runs `gh`.
#[derive(Debug, Clone)]
pub struct GhCli {
    /// The `PATH` gh is looked for on, and given: absolute folders only.
    path: OsString,
}

impl GhCli {
    /// `path` is the `PATH` to find `gh` on, normally the login shell's,
    /// since an app launched from Finder doesn't inherit it.
    pub fn new(path: OsString) -> Self {
        // A relative folder would be one in whatever folder Docent was started
        // from, and whoever supplies gh supplies the token.
        let folders = std::env::split_paths(&path).filter(|dir| dir.is_absolute());
        // Only fails on a `:` inside a folder, which `split_paths` can't give.
        let path = std::env::join_paths(folders).unwrap_or_default();
        Self { path }
    }

    /// Runs `gh auth token --hostname <host>`.
    pub(crate) async fn token(&self, host: &Host) -> Result<Token, ConnectError> {
        let output = self
            .run(&["auth", "token", "--hostname", host.as_str()])
            .await?;

        // gh exits non-zero when it has no token for the host. Its output is
        // not passed on: the hint in `NotLoggedIn` is the actionable part.
        let token = String::from_utf8(output.stdout)
            .ok()
            .map(|out| out.trim().to_string())
            .filter(|token| output.status.success() && !token.is_empty());
        token.map(Token::new).ok_or_else(|| {
            // Only the status, never stdout or stderr: either could hold a
            // token.
            eprintln!(
                "gh auth token --hostname {} gave no token: {}",
                host.as_str(),
                output.status
            );
            ConnectError::NotLoggedIn(host.as_str().to_string())
        })
    }

    /// Runs the first `gh` on the `PATH` that starts.
    ///
    /// Each is tried by its full path. Given a bare name and a `PATH` of its
    /// own, the standard library forks instead of using `posix_spawn`, and on
    /// macOS a child forked while another thread is setting up a system
    /// library is killed before it becomes gh.
    async fn run(&self, args: &[&str]) -> Result<Output, ConnectError> {
        let mut failure = ConnectError::GhNotFound;
        for dir in std::env::split_paths(&self.path).filter(|dir| dir.is_absolute()) {
            let started = Command::new(dir.join("gh"))
                .args(args)
                .env("PATH", &self.path)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output()
                .await;
            match started {
                Ok(output) => return Ok(output),
                Err(err) => match err.kind() {
                    ErrorKind::NotFound | ErrorKind::NotADirectory => {}
                    // Not one this user may run. A later one may be.
                    ErrorKind::PermissionDenied => {
                        failure = ConnectError::GhFailed(err.to_string());
                    }
                    _ => return Err(ConnectError::GhFailed(err.to_string())),
                },
            }
        }
        Err(failure)
    }
}
