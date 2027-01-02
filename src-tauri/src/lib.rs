mod agent_answer;
mod agent_run;
mod bind;
mod changed_files;
mod clone;
mod closed;
mod command_error;
mod data_folder;
mod drafts;
mod evict;
mod explain;
mod explain_prompt;
mod inbox;
mod links;
mod moves;
#[cfg(all(test, unix))]
mod pr_fixture;
mod prompt;
mod pull_profile;
mod reanchor;
mod remember;
mod review;
mod shell_env;
mod submit;
mod summary;
mod summary_prompt;
mod transcripts;
mod trust;
mod viewed;
mod waiting;
mod watch;
mod worktree;
mod worktrees;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clone::CloneUpdate;
use command_error::CommandError;
use data_folder::{DataAndStorage, DataFolder, SystemDirs};
use docent_agents::{AcpBackend, AgentBackend, AgentInfo, RunEnd, RunningAgents, profiles};
use docent_forge::{
    AccountSummary, Accounts, GhCli, PullOverview, PullThreads, ReviewThread, Section,
    SectionPulls, ThreadComment,
};
use docent_git::{ChangedFile, DiffOptions, FileDiff, Git, PrMovedBlock};
use docent_store::{
    AccountProfile, Draft, DraftId, NewAgentProfile, OpenReview, ProfileId, ProfileUses, RepoId,
    Store, ViewedFile, WatchedRepo,
};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::OnceCell;
use transcripts::Transcripts;
use worktrees::{Busy, InUse, Worktrees};

/// Process-wide state. Tokens live only in `accounts`, in memory.
///
/// `Default` builds the startup value handed to Tauri's `.manage()`: no
/// accounts yet (pointed at the real GitHub API) and no `PATH` read yet.
#[derive(Default)]
struct AppState {
    accounts: Accounts,
    /// The `PATH` that child processes use, read once from the login shell.
    child_path: OnceCell<OsString>,
    /// Set once the remembered hosts have been reconnected (or have failed).
    restored: OnceCell<()>,
    worktrees_in_use: InUse,
    /// The worktrees with an agent running in them.
    worktrees_busy: Busy,
    /// Each open PR's moved blocks, by base and head.
    moves: moves::MovesCache,
    explains: agent_answer::Turns,
    summaries: agent_answer::Turns,
    /// The agent runs whose transcripts are being written, or were read.
    known_runs: transcripts::Known,
    /// Stopped when the app quits.
    running_agents: RunningAgents,
}

impl AppState {
    /// The accounts, once the hosts remembered from the last launch have been
    /// reconnected. Startup begins this in the background; a command that
    /// arrives first waits for it rather than seeing a half-restored list.
    async fn accounts(&self, store: &Store) -> &Accounts {
        self.restored
            .get_or_init(|| async {
                if let Err(err) = remember::restore_all(&self.accounts, store, || self.gh()).await {
                    // Nothing to show this on yet; the user can still connect
                    // by hand in Settings.
                    eprintln!("Could not reconnect remembered hosts: {}", err.message);
                }
            })
            .await;
        &self.accounts
    }

    /// `gh` on the login shell's `PATH`.
    async fn gh(&self) -> GhCli {
        GhCli::new(self.child_path().await)
    }

    /// `git` on the login shell's `PATH`, with a scrubbed environment.
    async fn git(&self) -> Git {
        Git::new(self.child_path().await)
    }

    /// Agents on the login shell's `PATH`, with a scrubbed environment.
    async fn agents(&self) -> AcpBackend {
        AcpBackend::new(self.child_path().await, self.running_agents.clone())
    }

    /// The login shell's `PATH`, for child processes. Only a `PATH` the
    /// shell actually reported is kept; after a failure (say, a slow shell)
    /// the next call asks again.
    async fn child_path(&self) -> OsString {
        if let Some(path) = self.child_path.get() {
            return path.clone();
        }
        let shell = std::env::var_os("SHELL").map_or_else(|| "/bin/zsh".into(), PathBuf::from);
        match shell_env::login_shell_path(&shell, Duration::from_secs(10)).await {
            Some(path) => self.child_path.get_or_init(|| async { path }).await.clone(),
            None => shell_env::fallback_path(std::env::var_os("PATH")),
        }
    }
}

/// Connects a GitHub host with the token from the user's `gh` login, and
/// remembers its host name and login. The token stays in the Rust core's
/// memory; the UI and the store get the host and login only.
#[tauri::command]
async fn connect_host(
    host: String,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<AccountSummary, CommandError> {
    let accounts = state.accounts(&store).await;
    let gh = state.gh().await;
    remember::connect(accounts, &store, &host, &gh).await
}

/// The user's hosts, without their tokens. A host that failed to reconnect
/// at startup carries its error.
#[tauri::command]
async fn list_accounts(
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<AccountSummary>, CommandError> {
    Ok(state.accounts(&store).await.list())
}

/// Watches `repo` (`owner/name`) on the connected `host`, once the forge
/// confirms it exists.
#[tauri::command]
async fn watch_repo(
    host: String,
    repo: String,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<WatchedRepo, CommandError> {
    watch::watch(state.accounts(&store).await, &store, &host, &repo).await
}

/// The watched repos, sorted by host, owner and name.
#[tauri::command]
async fn list_watched_repos(store: State<'_, Store>) -> Result<Vec<WatchedRepo>, CommandError> {
    Ok(store.watched_repos().await?)
}

/// Stops watching a repo.
#[tauri::command]
async fn unwatch_repo(id: RepoId, store: State<'_, Store>) -> Result<(), CommandError> {
    Ok(store.unwatch_repo(id).await?)
}

/// Asks for a folder with the native picker. `None` means the user cancelled.
async fn pick_folder(app: &AppHandle, title: String) -> Result<Option<PathBuf>, CommandError> {
    let (picked, chosen) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(title)
        .pick_folder(move |folder| {
            let _ = picked.send(folder);
        });
    // A dropped sender (the dialog closed without answering) is a cancel.
    let Some(folder) = chosen.await.ok().flatten() else {
        return Ok(None);
    };
    folder.into_path().map(Some).map_err(|err| CommandError {
        kind: "invalid_path",
        message: err.to_string(),
    })
}

/// Asks for a folder with the native picker, then binds watched repo `id`
/// to the clone in it. Returns `None` if the user cancels. The folder comes
/// from the picker, never from the UI.
#[tauri::command]
async fn bind_repo(
    id: RepoId,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Option<WatchedRepo>, CommandError> {
    let repo = store.watched_repo(id).await?;
    let title = format!("Choose your clone of {}/{}", repo.owner, repo.name);
    let Some(folder) = pick_folder(&app, title).await? else {
        return Ok(None);
    };
    bind::bind(&store, &state.git().await, &repo, &folder)
        .await
        .map(Some)
}

/// Asks for a folder with the native picker, then clones watched repo `id`
/// into it and binds the clone. Returns `None` if the user cancels. Reports
/// to `on_progress` once a folder is picked.
#[tauri::command]
async fn clone_repo(
    id: RepoId,
    on_progress: Channel<CloneUpdate>,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Option<WatchedRepo>, CommandError> {
    let repo = store.watched_repo(id).await?;
    let title = format!("Choose where to clone {}/{}", repo.owner, repo.name);
    let Some(parent) = pick_folder(&app, title).await? else {
        return Ok(None);
    };
    clone::clone(&store, &state.git().await, &repo, &parent, |update| {
        // The window may have gone; the clone carries on without it.
        let _ = on_progress.send(update);
    })
    .await
    .map(Some)
}

/// Opens PR `number` of `owner/repo` on `host` in its own worktree, under
/// Docent's data folder. An unbound repo comes back as `unbound`, for the UI
/// to offer Bind or Clone. Stops the PR's Explain and summary first: the
/// worktree may move to another commit.
#[tauri::command]
async fn open_pr_worktree(
    host: String,
    owner: String,
    repo: String,
    number: u64,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<worktree::OpenedPr, CommandError> {
    let pr = viewed::PullRef {
        host,
        owner,
        repo,
        number,
    };
    tokio::join!(state.explains.stop(&pr), state.summaries.stop(&pr));
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (opened, _evicting) = worktrees
        .open(&pr.host, &pr.owner, &pr.repo, pr.number)
        .await;
    opened
}

/// The PR worktrees on disk, most recently opened first, for the Review
/// drawer's Open reviews.
#[tauri::command]
async fn list_open_reviews(store: State<'_, Store>) -> Result<Vec<OpenReview>, CommandError> {
    Ok(store.open_reviews().await?)
}

/// Removes a PR's worktree, which takes it out of Open reviews. Refused while
/// an agent is running in it. The UI names the PR, never a path.
#[tauri::command]
async fn remove_pr_worktree(
    pr: viewed::PullRef,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    worktrees
        .remove(&pr.host, &pr.owner, &pr.repo, pr.number)
        .await
}

/// The bytes a PR's worktree takes up. Reads the whole worktree, so the UI
/// asks for it on its own.
#[tauri::command]
async fn worktree_disk_use(
    pr: viewed::PullRef,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<u64, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    worktrees
        .disk_use(&pr.host, &pr.owner, &pr.repo, pr.number)
        .await
}

/// The files a PR changes, from its merge base to its head, read from its
/// open worktree.
#[tauri::command]
async fn changed_files(
    range: changed_files::PullRange,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<ChangedFile>, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (files, _evicting) = worktrees.changed_files(&range).await;
    files
}

/// One changed file's contents and git's hunks, read from its PR's open
/// worktree. `blobs` are the file's, as `changed_files` listed them, and
/// `options` the viewer's whitespace choice.
#[tauri::command]
async fn file_diff(
    range: changed_files::PullRange,
    blobs: changed_files::FileBlobs,
    options: DiffOptions,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<FileDiff, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (diff, _evicting) = worktrees.file_diff(&range, &blobs, options).await;
    diff
}

/// The blocks moved within and between a PR's changed files, each end
/// named by its file's path in `changed_files`. Found once per base and
/// head; the UI asks when a PR opens, without waiting on it.
#[tauri::command]
async fn moved_blocks(
    range: changed_files::PullRange,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<PrMovedBlock>, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (moves, _evicting) = worktrees.moved_blocks(&range, &state.moves).await;
    moves
}

/// The files ticked Viewed on a PR, with the head-side blob each was ticked at.
#[tauri::command]
async fn viewed_files(
    pr: viewed::PullRef,
    store: State<'_, Store>,
) -> Result<Vec<ViewedFile>, CommandError> {
    viewed::viewed_files(&store, &pr).await
}

/// Ticks a PR's file Viewed at its head-side `blob` (`null` for a deleted
/// file), or unticks it.
#[tauri::command]
async fn set_file_viewed(
    pr: viewed::PullRef,
    path: String,
    blob: Option<String>,
    viewed: bool,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    viewed::set_file_viewed(&store, &pr, &path, blob.as_deref(), viewed).await
}

/// Moves a PR to Waiting on author by hand, at its head commit `head`. The
/// record stays on this machine.
#[tauri::command]
async fn wait_on_author(
    pr: viewed::PullRef,
    head: String,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    waiting::wait_on_author(&store, &pr, &head).await
}

/// **Back to inbox**: undoes a PR's move to Waiting on author by hand.
#[tauri::command]
async fn back_to_inbox(pr: viewed::PullRef, store: State<'_, Store>) -> Result<(), CommandError> {
    waiting::back_to_inbox(&store, &pr).await
}

/// A PR's pending review comments, oldest first.
#[tauri::command]
async fn list_drafts(
    pr: viewed::PullRef,
    store: State<'_, Store>,
) -> Result<Vec<Draft>, CommandError> {
    drafts::list_drafts(&store, &pr).await
}

/// Moves a PR's pending comments to the commits its diff now compares, marks
/// those whose lines changed stale, and returns them all, oldest first. The
/// review page asks on opening a PR. A failure changes none of them.
#[tauri::command]
async fn reanchor_drafts(
    range: changed_files::PullRange,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<Draft>, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (drafts, _evicting) = worktrees.reanchor_drafts(&range).await;
    drafts
}

/// Adds a pending comment to a PR's review, on lines of the diff that `range`
/// compares. The PR's worktree must be open.
#[tauri::command]
async fn create_draft(
    range: changed_files::PullRange,
    draft: drafts::DraftInput,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Draft, CommandError> {
    let worktrees = worktrees(&app, &state, &store).await?;
    // The eviction carries on in the background.
    let (created, _evicting) = worktrees.create_draft(&range, draft).await;
    created
}

/// Replaces a pending comment's text.
#[tauri::command]
async fn edit_draft(
    id: DraftId,
    body: String,
    store: State<'_, Store>,
) -> Result<Draft, CommandError> {
    drafts::edit_draft(&store, id, &body).await
}

/// Drops a pending comment.
#[tauri::command]
async fn delete_draft(id: DraftId, store: State<'_, Store>) -> Result<(), CommandError> {
    drafts::delete_draft(&store, id).await
}

/// Sends all of a PR's pending comments as one review with `review`'s
/// verdict and summary, then drops them. Refused while any is stale; kept
/// if the forge refuses the review.
#[tauri::command]
async fn submit_review(
    pr: viewed::PullRef,
    review: submit::ReviewInput,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    let accounts = state.accounts(&store).await;
    submit::submit_review(accounts, &store, &pr, review).await
}

/// Posts one comment on a PR right away, on its own, leaving its pending
/// comments alone. Its lines were read at `head_sha`. Watched repos only.
#[tauri::command]
async fn post_comment(
    pr: viewed::PullRef,
    head_sha: String,
    comment: drafts::DraftInput,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<ReviewThread, CommandError> {
    let accounts = state.accounts(&store).await;
    submit::post_comment(accounts, &store, &pr, &head_sha, comment).await
}

/// The saved agent profiles, each with the known agent it starts, if any.
#[tauri::command]
async fn list_agent_profiles(
    store: State<'_, Store>,
) -> Result<Vec<profiles::ListedProfile>, CommandError> {
    Ok(profiles::list(&store).await?)
}

/// The agents Docent can run, and where each is on the login shell's `PATH`.
/// Starts none of them.
#[tauri::command]
async fn detect_agents(
    state: State<'_, AppState>,
) -> Result<Vec<profiles::DetectedAgent>, CommandError> {
    Ok(profiles::detect(&state.child_path().await))
}

/// Saves a new agent profile.
#[tauri::command]
async fn create_agent_profile(
    profile: NewAgentProfile,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    Ok(profiles::create(&store, profile).await?)
}

/// Replaces an agent profile.
#[tauri::command]
async fn update_agent_profile(
    id: ProfileId,
    profile: NewAgentProfile,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    Ok(profiles::update(&store, id, profile).await?)
}

/// Starts saved profile `id`'s agent in an empty folder, asks who it is and
/// stops it. `None` is an agent that doesn't name itself. The webview sends
/// only an id, so it can't choose what runs.
#[tauri::command]
async fn test_agent_profile(
    id: ProfileId,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Option<AgentInfo>, CommandError> {
    let profile = profiles::find(&store, id).await?;
    Ok(state.agents().await.test_launch(&profile).await?)
}

/// The accounts and repos that use agent profile `id`, for the UI to name
/// before deleting it.
#[tauri::command]
async fn agent_profile_uses(
    id: ProfileId,
    store: State<'_, Store>,
) -> Result<ProfileUses, CommandError> {
    Ok(store.profile_uses(id).await?)
}

/// The accounts that have an agent profile. A repo's own is on its
/// `WatchedRepo`.
#[tauri::command]
async fn list_account_profiles(
    store: State<'_, Store>,
) -> Result<Vec<AccountProfile>, CommandError> {
    Ok(store.account_profiles().await?)
}

/// Chooses the agent profile for the account on `host`; `null` is none.
#[tauri::command]
async fn set_account_profile(
    host: String,
    profile: Option<ProfileId>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    Ok(store.set_account_profile(&host, profile).await?)
}

/// Chooses a watched repo's own agent profile; `null` uses its account's.
#[tauri::command]
async fn set_repo_profile(
    id: RepoId,
    profile: Option<ProfileId>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    Ok(store.set_repo_profile(id, profile).await?)
}

/// The agent profile that `pr`'s repo uses, and the repo to choose one for.
#[tauri::command]
async fn pull_profile(
    pr: viewed::PullRef,
    store: State<'_, Store>,
) -> Result<pull_profile::PullProfile, CommandError> {
    pull_profile::pull_profile(&store, &pr).await
}

/// Asks the PR's agent a question about one hunk, and streams the answer to `on_text`.
/// Trusted PRs only. Replaces the PR's last Explain, and keeps
/// a finished answer.
#[tauri::command]
async fn explain_hunk(
    request: explain::ExplainRequest,
    on_text: Channel<String>,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<RunEnd, CommandError> {
    // Before anything waits, so a Cancel sent after this finds it.
    let turn = state.explains.start(&request.range.pr());
    let accounts = state.accounts(&store).await;
    let worktrees = worktrees(&app, &state, &store).await?;
    let agents = state.agents().await;
    explain::explain(accounts, &worktrees, &agents, &request, turn, |text| {
        // The window may have gone.
        let _ = on_text.send(text);
    })
    .await
}

/// The Explain answers kept for the commits `range` compares. Starts no
/// agent.
#[tauri::command]
async fn kept_answers(
    range: changed_files::PullRange,
    store: State<'_, Store>,
) -> Result<Vec<explain::KeptAnswer>, CommandError> {
    explain::kept_answers(&store, &range).await
}

/// Stops the PR's Explain, if one is running.
#[tauri::command]
fn cancel_explain(pr: viewed::PullRef, state: State<'_, AppState>) {
    state.explains.cancel(&pr);
}

/// The summary kept for the changes `range` compares, or whether the UI
/// should start one now, and if not why. Starts no agent.
#[tauri::command]
async fn summary_on_open(
    range: changed_files::PullRange,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<summary::OnOpen, CommandError> {
    let accounts = state.accounts(&store).await;
    let worktrees = worktrees(&app, &state, &store).await?;
    summary::on_open(accounts, &worktrees, &range).await
}

/// Asks the PR's agent for a summary of it, and streams the text to
/// `on_text`. Trusted PRs only. Replaces the PR's last summary, and keeps a
/// finished one.
#[tauri::command]
async fn summarize_pull(
    range: changed_files::PullRange,
    on_text: Channel<String>,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<RunEnd, CommandError> {
    // Before anything waits, so a Cancel sent after this finds it.
    let turn = state.summaries.start(&range.pr());
    let accounts = state.accounts(&store).await;
    let worktrees = worktrees(&app, &state, &store).await?;
    let agents = state.agents().await;
    summary::summarize(accounts, &worktrees, &agents, &range, turn, |text| {
        // The window may have gone.
        let _ = on_text.send(text);
    })
    .await
}

/// Stops the PR's summary, if one is running.
#[tauri::command]
fn cancel_summary(pr: viewed::PullRef, state: State<'_, AppState>) {
    state.summaries.cancel(&pr);
}

/// The agent runs on a PR, newest first, for the activity drawer.
#[tauri::command]
async fn agent_activity(
    pr: viewed::PullRef,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<transcripts::Run>, CommandError> {
    let transcripts = worktrees(&app, &state, &store).await?.transcripts;
    transcripts::activity(&store, transcripts, &pr).await
}

/// What happened in agent run `run` on a PR, so far if it's still going. The
/// UI names the PR and the run's number, never a path.
#[tauri::command]
async fn agent_transcript(
    pr: viewed::PullRef,
    run: u64,
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<transcripts::Entry>, CommandError> {
    let transcripts = worktrees(&app, &state, &store).await?.transcripts;
    transcripts::transcript(&store, transcripts, &pr, run).await
}

/// Whether opening a PR may start its summary.
#[tauri::command]
async fn auto_summary(store: State<'_, Store>) -> Result<bool, CommandError> {
    Ok(store.auto_summary().await?)
}

/// Switches starting summaries on or off, from the next PR opened.
#[tauri::command]
async fn set_auto_summary(on: bool, store: State<'_, Store>) -> Result<(), CommandError> {
    Ok(store.set_auto_summary(on).await?)
}

/// How many days agent transcripts are kept.
#[tauri::command]
async fn transcript_days(store: State<'_, Store>) -> Result<u32, CommandError> {
    Ok(store.transcript_days().await?)
}

/// Changes how many days agent transcripts are kept, from the next start.
#[tauri::command]
async fn set_transcript_days(days: u32, store: State<'_, Store>) -> Result<(), CommandError> {
    Ok(store.set_transcript_days(days).await?)
}

/// Deletes every agent transcript, except those of runs in progress. The UI
/// asks the user first, and sends no path.
#[tauri::command]
async fn clear_transcripts(app: AppHandle, state: State<'_, AppState>) -> Result<(), CommandError> {
    transcripts::clear_all(&transcripts_folder(&app, &state)?).await
}

/// Deletes an agent profile, and clears it from whatever uses it. The UI
/// warns the user first.
#[tauri::command]
async fn delete_agent_profile(id: ProfileId, store: State<'_, Store>) -> Result<(), CommandError> {
    Ok(store.delete_agent_profile(id).await?)
}

/// The folder in Docent's data folder that holds every PR worktree, and what
/// working in it needs.
async fn worktrees(
    app: &AppHandle,
    state: &AppState,
    store: &Store,
) -> Result<Worktrees, CommandError> {
    Ok(Worktrees {
        in_use: state.worktrees_in_use.clone(),
        busy: state.worktrees_busy.clone(),
        store: store.clone(),
        git: state.git().await,
        root: data_folder(app)?.path().join("worktrees"),
        transcripts: transcripts_folder(app, state)?,
    })
}

/// The folder in Docent's data folder that holds every agent transcript.
fn transcripts_folder(app: &AppHandle, state: &AppState) -> Result<Transcripts, CommandError> {
    let root = data_folder(app)?.path().join("transcripts");
    Ok(Transcripts::new(root, state.known_runs.clone()))
}

/// Docent's data folder, from Tauri's path resolver.
fn data_folder(app: &AppHandle) -> Result<DataFolder, CommandError> {
    let path = app.path().app_data_dir().map_err(|err| CommandError {
        kind: "invalid_path",
        message: format!("Docent couldn't find its data folder: {err}"),
    })?;
    Ok(DataFolder::new(path))
}

/// Docent's data folder and the webview folders it leaves out, for
/// Settings → Data and Storage.
#[tauri::command]
fn data_and_storage(app: AppHandle) -> Result<DataAndStorage, CommandError> {
    let folder = data_folder(&app)?;
    let paths = app.path();
    let unresolved = |err: tauri::Error| CommandError {
        kind: "invalid_path",
        message: format!("Docent couldn't find the webview's folders: {err}"),
    };
    let dirs = SystemDirs {
        home: paths.home_dir().map_err(unresolved)?,
        local_data: paths.app_local_data_dir().map_err(unresolved)?,
        cache: paths.app_cache_dir().map_err(unresolved)?,
        identifier: app.config().identifier.clone(),
    };
    let platform = std::env::consts::OS;
    Ok(DataAndStorage {
        webview_folders: folder.webview_folders(platform, &dirs),
        path: folder.path().to_path_buf(),
        platform,
    })
}

/// Shows Docent's data folder in Finder, Explorer or the file manager. It
/// takes no path: the webview can reveal this folder and nothing else.
#[tauri::command]
fn reveal_data_folder(app: AppHandle) -> Result<(), CommandError> {
    let folder = data_folder(&app)?;
    tauri_plugin_opener::reveal_item_in_dir(folder.path()).map_err(|err| CommandError {
        kind: "reveal_failed",
        message: format!("Docent couldn't show {}: {err}", folder.path().display()),
    })
}

/// Opens a link from rendered Markdown in the user's default browser. The
/// link comes from the webview, so `web_url` decides whether it may open.
/// Off the main thread, because the opener waits for the system's launcher.
#[tauri::command(async)]
fn open_link(link: String) -> Result<(), CommandError> {
    let url = links::web_url(&link)?;
    tauri_plugin_opener::open_url(url.as_str(), None::<&str>).map_err(|err| CommandError {
        kind: "open_failed",
        message: format!("Docent couldn't open the link in your browser: {err}"),
    })
}

/// Removes the worktrees and pins of PRs that closed or merged. The inbox
/// runs it on each refresh.
#[tauri::command]
async fn remove_closed_worktrees(
    app: AppHandle,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    let accounts = state.accounts(&store).await;
    worktrees(&app, &state, &store)
        .await?
        .remove_done(accounts)
        .await;
    Ok(())
}

/// The open PRs in each of the inbox's `sections` (`review_requested`,
/// `waiting_on_author`, `assigned`, `authored` or `mentioned`), in watched
/// repos, from every connected host, newest first: one answer per section,
/// in order. Hosts that couldn't be asked are listed with their errors.
/// Sections asked together share the forge's fetches, so the review
/// lifecycle's groups are asked for in one call.
#[tauri::command]
async fn list_sections(
    sections: Vec<Section>,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<Vec<SectionPulls>, CommandError> {
    inbox::sections_pulls(state.accounts(&store).await, &store, &sections).await
}

/// The description, checks and timeline of PR `number` in `owner/repo` on
/// `host`, for the review page's Overview tab. Watched repos only.
#[tauri::command]
async fn pull_overview(
    host: String,
    owner: String,
    repo: String,
    number: u64,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<PullOverview, CommandError> {
    let accounts = state.accounts(&store).await;
    review::pull_overview(accounts, &store, &host, &owner, &repo, number).await
}

/// The review threads on PR `number` in `owner/repo` on `host`, for showing
/// them in the diff. Watched repos only.
#[tauri::command]
async fn review_threads(
    host: String,
    owner: String,
    repo: String,
    number: u64,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<PullThreads, CommandError> {
    let accounts = state.accounts(&store).await;
    review::review_threads(accounts, &store, &host, &owner, &repo, number).await
}

/// Posts `body` as a reply to review comment `comment_id` on PR `number` in
/// `owner/repo` on `host`, right away. Watched repos only.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn reply_to_thread(
    host: String,
    owner: String,
    repo: String,
    number: u64,
    comment_id: u64,
    body: String,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<ThreadComment, CommandError> {
    let accounts = state.accounts(&store).await;
    review::reply_to_thread(
        accounts, &store, &host, &owner, &repo, number, comment_id, &body,
    )
    .await
}

/// Whether a PR is trusted, and whether its branch is in the repo itself.
/// The core asks the forge; the webview can't say. Watched repos only.
#[tauri::command]
async fn pull_trust(
    pr: viewed::PullRef,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<trust::PullTrust, CommandError> {
    trust::pull_trust(state.accounts(&store).await, &store, &pr).await
}

/// Trusts the watched repo a PR is in, and all its future branches. The UI
/// confirms with the user first.
#[tauri::command]
async fn trust_repo(
    pr: viewed::PullRef,
    state: State<'_, AppState>,
    store: State<'_, Store>,
) -> Result<(), CommandError> {
    trust::trust_repo(state.accounts(&store).await, &store, &pr).await
}

/// The app version, shown in the UI so a bug report can name it.
///
/// `env!` reads `CARGO_PKG_VERSION` at compile time. Cargo sets it from the
/// workspace `version` in `Cargo.toml`, and the string is baked into the
/// binary, so the user's environment at runtime plays no part.
#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| {
            // Without its database the app has nothing to show, so a failure
            // here stops startup with the reason.
            let path = DataFolder::new(app.path().app_data_dir()?).store_file();
            let store = tauri::async_runtime::block_on(Store::open(&path))?;
            app.manage(store);
            // On its own, as reconnecting below can wait on the network.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let expired = match transcripts_folder(&handle, &handle.state::<AppState>()) {
                    Ok(folder) => transcripts::expire(&handle.state::<Store>(), &folder).await,
                    Err(err) => Err(err),
                };
                if let Err(err) = expired {
                    eprintln!("Could not delete expired transcripts: {}", err.message);
                }
            });
            // Reconnect remembered hosts now, off the main thread, so the
            // window opens without waiting on `gh` or the network. Then
            // remove the worktrees and manual moves of PRs that closed since
            // the last launch.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                let store = handle.state::<Store>();
                let accounts = state.accounts(&store).await;
                match worktrees(&handle, &state, &store).await {
                    Ok(worktrees) => worktrees.remove_done(accounts).await,
                    Err(err) => eprintln!("Could not check for closed PRs: {}", err.message),
                }
                if let Err(err) = waiting::prune(accounts, &store).await {
                    eprintln!("Could not drop closed PRs' manual moves: {}", err.message);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            agent_activity,
            agent_profile_uses,
            agent_transcript,
            app_version,
            auto_summary,
            back_to_inbox,
            bind_repo,
            cancel_explain,
            cancel_summary,
            changed_files,
            clear_transcripts,
            clone_repo,
            connect_host,
            create_agent_profile,
            create_draft,
            data_and_storage,
            delete_agent_profile,
            delete_draft,
            detect_agents,
            edit_draft,
            explain_hunk,
            file_diff,
            kept_answers,
            list_account_profiles,
            list_accounts,
            list_agent_profiles,
            list_drafts,
            list_open_reviews,
            list_sections,
            list_watched_repos,
            moved_blocks,
            open_link,
            open_pr_worktree,
            pull_overview,
            reanchor_drafts,
            pull_trust,
            review_threads,
            reply_to_thread,
            remove_closed_worktrees,
            remove_pr_worktree,
            reveal_data_folder,
            set_account_profile,
            set_auto_summary,
            set_file_viewed,
            set_repo_profile,
            set_transcript_days,
            pull_profile,
            submit_review,
            summarize_pull,
            summary_on_open,
            post_comment,
            test_agent_profile,
            transcript_days,
            trust_repo,
            unwatch_repo,
            update_agent_profile,
            viewed_files,
            wait_on_author,
            watch_repo,
            worktree_disk_use
        ])
        .build(tauri::generate_context!())
        .expect("Tauri failed to start the app; nothing can run without it")
        .run(|app, event| {
            // The process ends without dropping what is still running.
            if let tauri::RunEvent::Exit = event {
                app.state::<AppState>().running_agents.stop_all();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_matches_the_bundle_version() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json is valid JSON");

        assert_eq!(Some(app_version()), conf["version"].as_str());
    }

    /// `reveal_data_folder` calls the opener from Rust on the core's own
    /// path, and `open_link` only on a URL that `links::web_url` passed. The
    /// plugin isn't registered and the webview is granted none of its
    /// permissions, so a page can't open or reveal a path it chooses.
    #[test]
    fn the_webview_cannot_open_or_reveal_paths_itself() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("the capability is valid JSON");
        let permissions = capability["permissions"]
            .as_array()
            .expect("the capability lists permissions");

        let opener = |permission: &serde_json::Value| {
            // A permission is a name, or an object with an `identifier`.
            let name = permission.as_str().or(permission["identifier"].as_str());
            name.is_some_and(|name| name.starts_with("opener:"))
        };
        assert!(!permissions.iter().any(opener), "{permissions:?}");
    }

    /// One CSP directive's sources from `tauri.conf.json`'s `key` (`csp` or
    /// `devCsp`).
    fn csp_sources(key: &str, directive: &str) -> Vec<String> {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json is valid JSON");
        let sources = conf["app"]["security"][key][directive]
            .as_str()
            .unwrap_or_else(|| panic!("{key} sets {directive}"));
        sources.split_whitespace().map(str::to_string).collect()
    }

    /// PR bodies, comments and agent output are hostile (PLAN §5.6), so no
    /// script may come from anywhere but the app's own bundle: no inline
    /// script, no eval, no remote host. Tauri adds hashes for its own
    /// injected scripts at build time.
    #[test]
    fn the_csp_runs_only_the_apps_own_scripts() {
        for key in ["csp", "devCsp"] {
            assert_eq!(csp_sources(key, "default-src"), ["'self'"], "{key}");
            assert_eq!(csp_sources(key, "script-src"), ["'self'"], "{key}");
            for directive in ["object-src", "frame-src", "base-uri", "form-action"] {
                assert_eq!(csp_sources(key, directive), ["'none'"], "{key} {directive}");
            }
        }
    }
}
