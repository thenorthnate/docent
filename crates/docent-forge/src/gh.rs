use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;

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
    ///
    /// gh is started by its full path. Given a bare name and a `PATH` of its
    /// own, the standard library forks instead of using `posix_spawn`, and on
    /// macOS a child forked while another thread is setting up a system
    /// library is killed before it becomes gh.
    pub(crate) async fn token(&self, host: &Host) -> Result<Token, ConnectError> {
        let program = find_gh(&self.path).ok_or(ConnectError::GhNotFound)?;
        let output = Command::new(program)
            .args(["auth", "token", "--hostname", host.as_str()])
            .env("PATH", &self.path)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|err| match err.kind() {
                ErrorKind::NotFound => ConnectError::GhNotFound,
                _ => ConnectError::GhFailed(err.to_string()),
            })?;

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
}

/// The first `gh` in the folders of `path` that can be run.
fn find_gh(path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join("gh"))
        .find(|file| file.is_absolute() && is_executable(file))
}

fn is_executable(file: &Path) -> bool {
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
    metadata.is_file() && mode & 0o111 != 0
}
