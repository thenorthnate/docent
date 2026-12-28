//! How `gh` is found and started.
#![cfg(unix)]

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use docent_forge::{Accounts, ConnectError, GhCli};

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

/// A `gh` in `dir` that writes the `PATH` it was given to `ran` there, then
/// fails.
fn fake_gh(dir: &Path, mode: u32) {
    let gh = dir.join("gh");
    let script = format!(
        "#!/bin/sh\necho \"$PATH\" > '{}'\nexit 1\n",
        dir.join("ran").display()
    );
    std::fs::write(&gh, script).expect("write fake gh");
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn ran(dir: &Path) -> bool {
    dir.join("ran").exists()
}

/// Asks the `gh` on `path` for a token, and returns why there was none.
async fn run_gh(path: impl Into<OsString>) -> ConnectError {
    Accounts::with_api_base(|_| unreachable!("no API call without a token"))
        .connect("github.com", &GhCli::new(path.into()))
        .await
        .expect_err("the fake gh always fails")
}

fn not_logged_in() -> ConnectError {
    ConnectError::NotLoggedIn("github.com".to_string())
}

/// On macOS a forked child runs libSystem's fork handlers before it becomes
/// gh. If another thread is partway through setting up a system library, they
/// find its lock held for ever and the child is killed, which looks like not
/// being logged in. `posix_spawn` runs no fork handlers, so one that counts
/// shows which was used.
#[tokio::test]
async fn gh_is_started_without_forking_this_process() {
    // SAFETY: the handler only adds to an atomic, which is safe in a fork.
    let registered = unsafe { pthread_atfork(Some(count_fork), None, None) };
    assert_eq!(registered, 0);
    let bin = tempfile::tempdir().expect("temp dir");
    fake_gh(bin.path(), 0o755);

    let err = run_gh(bin.path()).await;

    assert_eq!(err, not_logged_in());
    assert!(ran(bin.path()));
    assert_eq!(FORKS.load(Ordering::Relaxed), 0, "gh was forked");
}

#[tokio::test]
async fn the_first_gh_on_the_path_that_can_run_is_used() {
    let [folder, unrunnable, not_ours, first, second] =
        std::array::from_fn(|_| tempfile::tempdir().expect("temp dir"));
    std::fs::create_dir(folder.path().join("gh")).unwrap();
    fake_gh(unrunnable.path(), 0o644);
    // Others may run it, but its owner, this user, may not.
    fake_gh(not_ours.path(), 0o611);
    fake_gh(first.path(), 0o755);
    fake_gh(second.path(), 0o755);
    let path = std::env::join_paths(
        [&folder, &unrunnable, &not_ours, &first, &second].map(|dir| dir.path()),
    )
    .expect("join PATH");

    let err = run_gh(path).await;

    assert_eq!(err, not_logged_in());
    assert!(ran(first.path()));
    assert!(!ran(second.path()));
}

// ---- Denial tests: whoever supplies gh supplies the token. ----

/// A relative folder means one in whatever folder Docent was started from,
/// which could be a checkout of someone else's code.
#[tokio::test]
async fn a_gh_in_a_relative_folder_is_never_run() {
    let started_in = tempfile::tempdir().expect("temp dir");
    let bin = started_in.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    fake_gh(started_in.path(), 0o755);
    fake_gh(&bin, 0o755);
    // The whole process moves, but every other test uses full paths.
    let before = std::env::current_dir().expect("current dir");
    std::env::set_current_dir(started_in.path()).expect("change folder");

    let mut errors = vec![];
    for path in ["", ".", "bin", ":./bin:"] {
        errors.push((path, run_gh(path).await));
    }

    std::env::set_current_dir(before).expect("change back");
    for (path, err) in errors {
        assert_eq!(err, ConnectError::GhNotFound, "PATH={path:?}");
    }
    assert!(!ran(started_in.path()) && !ran(&bin));
}

/// gh looks for its own helpers, such as git, on the `PATH` it is given.
#[tokio::test]
async fn gh_is_given_no_relative_folders_to_look_in() {
    let bin = tempfile::tempdir().expect("temp dir");
    fake_gh(bin.path(), 0o755);
    let dir = bin.path().to_str().unwrap();

    let err = run_gh(format!(".:{dir}::bin:/usr/bin")).await;

    assert_eq!(err, not_logged_in());
    let given = std::fs::read_to_string(bin.path().join("ran")).expect("the fake gh ran");
    assert_eq!(given.trim(), format!("{dir}:/usr/bin"));
}
