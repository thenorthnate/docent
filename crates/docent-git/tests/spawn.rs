//! How the git runner finds and starts git.
#![cfg(unix)]

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use docent_git::{Git, GitError};

static FORKS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn count_fork() {
    FORKS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" {
    fn pthread_atfork(
        prepare: Option<extern "C" fn()>,
        parent: Option<extern "C" fn()>,
        child: Option<extern "C" fn()>,
    ) -> std::ffi::c_int;
}

/// A `git` in `dir` that writes `ran` there, then fails.
fn fake_git(dir: &Path, mode: u32) {
    let git = dir.join("git");
    let script = format!(
        "#!/bin/sh\necho > '{}'\nexit 1\n",
        dir.join("ran").display()
    );
    std::fs::write(&git, script).expect("write fake git");
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn ran(dir: &Path) -> bool {
    dir.join("ran").exists()
}

/// Runs git in `cwd`, looking for it on `path`.
async fn run_git(path: impl Into<OsString>, cwd: &Path) -> Result<(), GitError> {
    Git::new(path.into())
        .check_clone(cwd, "github.com", "octocat", "Hello-World")
        .await
        .map(|_| ())
}

/// On macOS a forked child runs libSystem's fork handlers before it becomes
/// git. If another thread is partway through setting up a system library, they
/// find its lock held for ever and the child is killed, so git fails for no
/// reason, saying nothing. `posix_spawn` runs no fork handlers, so one that
/// counts shows which was used.
#[tokio::test]
async fn git_is_started_without_forking_this_process() {
    // SAFETY: the handler only adds to an atomic, which is safe in a fork.
    let registered = unsafe { pthread_atfork(Some(count_fork), None, None) };
    assert_eq!(registered, 0);
    let dir = tempfile::tempdir().expect("temp dir");
    fake_git(dir.path(), 0o755);
    let git = Git::new(dir.path().into());

    let run = git
        .check_clone(dir.path(), "github.com", "octocat", "Hello-World")
        .await;
    assert!(run.is_err() && ran(dir.path()), "git ran, and failed");
    std::fs::remove_file(dir.path().join("ran")).unwrap();
    let watched = git
        .clone_repo(dir.path(), "github.com", "octocat", "Hello-World", |_| {})
        .await;
    assert!(watched.is_err() && ran(dir.path()), "git ran, and failed");

    assert_eq!(FORKS.load(Ordering::Relaxed), 0, "git was forked");
}

/// Git runs in a PR's worktree, so a relative folder on the `PATH` would let
/// the PR supply the program.
#[tokio::test]
async fn a_git_in_the_folder_it_runs_in_is_never_used() {
    let worktree = tempfile::tempdir().expect("temp dir");
    fake_git(worktree.path(), 0o755);
    std::fs::create_dir(worktree.path().join("bin")).unwrap();
    fake_git(&worktree.path().join("bin"), 0o755);

    for path in ["", ".", "bin", ":./bin:"] {
        let result = run_git(path, worktree.path()).await;

        assert_eq!(result, Err(GitError::NotFound), "PATH={path:?}");
    }
    assert!(!ran(worktree.path()) && !ran(&worktree.path().join("bin")));
}

#[tokio::test]
async fn the_first_git_on_the_path_that_can_run_is_used() {
    let [folder, unrunnable, not_ours, first, second] =
        std::array::from_fn(|_| tempfile::tempdir().expect("temp dir"));
    std::fs::create_dir(folder.path().join("git")).unwrap();
    fake_git(unrunnable.path(), 0o644);
    // Others may run it, but not its owner.
    fake_git(not_ours.path(), 0o655);
    fake_git(first.path(), 0o755);
    fake_git(second.path(), 0o755);
    let path = std::env::join_paths(
        [&folder, &unrunnable, &not_ours, &first, &second].map(|dir| dir.path()),
    )
    .expect("join PATH");

    let result = run_git(path, first.path()).await;

    assert!(result.is_err(), "the fake git always fails");
    assert!(ran(first.path()));
    assert!(!ran(second.path()));
}

/// Git looks for ssh and credential helpers on the `PATH` it is given, from
/// the same folder.
#[tokio::test]
async fn git_is_given_no_relative_folders_to_look_in() {
    let bin = tempfile::tempdir().expect("temp dir");
    let git = bin.path().join("git");
    let seen = bin.path().join("seen");
    let script = format!("#!/bin/sh\necho \"$PATH\" > '{}'\nexit 1\n", seen.display());
    std::fs::write(&git, script).expect("write fake git");
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let bin = bin.path().to_str().unwrap();

    let result = run_git(format!(".:{bin}::bin:/usr/bin"), Path::new(bin)).await;

    assert!(result.is_err(), "the fake git always fails");
    let seen = std::fs::read_to_string(seen).expect("the fake git ran");
    assert_eq!(seen.trim(), format!("{bin}:/usr/bin"));
}
