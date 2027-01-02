//! What each agent run on a PR was told, said and did (PLAN §5.6): a file
//! per run, written as it happens, so a crash leaves what came before it.

mod delete;

use std::collections::HashMap;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use docent_agents::{RunEnd, RunEvent, ToolStatus};
use docent_store::{RepoId, Store};
use serde::{Deserialize, Serialize};

use crate::command_error::CommandError;
use crate::viewed::PullRef;

pub use delete::{clear_all, delete_with_worktree, expire};

/// How much of a run's text and tool calls is kept. The longest answer shown
/// is well under it, even in small pieces. Permission requests and the ending are kept whatever came
/// before, so an agent can't hide a refusal behind noise.
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// The runs this process has written or read to the end, by file. What it
/// says is running is; a file with no end that isn't in it was cut off.
pub type Known = Arc<Mutex<HashMap<PathBuf, Run>>>;

/// Docent's transcripts folder.
#[derive(Clone)]
pub struct Transcripts {
    root: PathBuf,
    known: Known,
}

/// A run, as the activity drawer lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    /// When it started, in milliseconds since 1970. No two of a PR's match.
    pub id: u64,
    pub title: String,
    /// The profile's name.
    pub agent: String,
    pub state: RunState,
    /// How many of the agent's permission requests were refused.
    pub refused: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    /// Docent stopped before the run did.
    Interrupted,
    Finished,
    Unfinished,
    Cancelled,
    Failed,
}

impl From<RunEnd> for RunState {
    fn from(end: RunEnd) -> Self {
        match end {
            RunEnd::Finished => Self::Finished,
            RunEnd::Unfinished => Self::Unfinished,
            RunEnd::Cancelled => Self::Cancelled,
        }
    }
}

/// One line of a transcript. Its text comes from the PR and the agent, so it
/// is shown as untrusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Started {
        title: String,
        agent: String,
        prompt: String,
    },
    Text {
        text: String,
    },
    Tool {
        id: String,
        title: Option<String>,
        status: Option<ToolStatus>,
    },
    Permission {
        tool: String,
        allowed: bool,
    },
    /// Text and tool calls after this weren't kept.
    Truncated,
    Ended {
        state: RunState,
        error: Option<String>,
    },
}

impl From<&RunEvent> for Entry {
    fn from(event: &RunEvent) -> Self {
        match event.clone() {
            RunEvent::Text { text } => Self::Text { text },
            RunEvent::Permission { tool, allowed } => Self::Permission { tool, allowed },
            RunEvent::Tool { id, title, status } => Self::Tool { id, title, status },
        }
    }
}

impl Transcripts {
    pub fn new(root: PathBuf, known: Known) -> Self {
        Self { root, known }
    }

    /// Starts the transcript of a run on PR `number`.
    pub fn start(
        &self,
        repo: RepoId,
        number: u64,
        title: &str,
        agent: &str,
        prompt: &str,
    ) -> std::io::Result<Recorder> {
        // Held until the run is known to be in progress. Without that, a
        // delete could take its file, or it could be listed as interrupted.
        let mut known = lock(&self.known);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(self.folder(repo, number))?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut id = now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0));
        let (path, file) = loop {
            let path = self.file(repo, number, id);
            let mut new = OpenOptions::new();
            match new.append(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) => break (path, file),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => id += 1,
                Err(err) => return Err(err),
            }
        };
        // Tells another Docent that the run is in progress, until the file is
        // closed. Where files can't be locked, the run goes on without.
        let _ = file.try_lock();
        let run = Run {
            id,
            title: title.to_string(),
            agent: agent.to_string(),
            state: RunState::Running,
            refused: 0,
        };
        known.insert(path.clone(), run);
        drop(known);
        let started = Entry::Started {
            title: title.to_string(),
            agent: agent.to_string(),
            prompt: prompt.to_string(),
        };
        let mut recorder = Recorder {
            known: self.known.clone(),
            path,
            file,
            kept: 0,
            warned: false,
        };
        recorder.write(&started)?;
        Ok(recorder)
    }

    /// The runs on a PR, newest first.
    pub fn list(&self, repo: RepoId, number: u64) -> std::io::Result<Vec<Run>> {
        let folder = match std::fs::read_dir(self.folder(repo, number)) {
            Ok(folder) => folder,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let mut runs = Vec::new();
        for entry in folder {
            let path = entry?.path();
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str()?.parse().ok());
            let Some(id) = id else { continue };
            let known = lock(&self.known).get(&path).cloned();
            let run = match known {
                Some(run) => Some(run),
                None => self.load(id, &path),
            };
            runs.extend(run);
        }
        runs.sort_by_key(|run| std::cmp::Reverse(run.id));
        Ok(runs)
    }

    /// What happened in run `id` on a PR. Text that came in pieces is one
    /// entry, and so is a tool call with its changes.
    pub fn read(&self, repo: RepoId, number: u64, id: u64) -> std::io::Result<Vec<Entry>> {
        Ok(merged(lines(&self.file(repo, number, id))?))
    }

    /// The run in `path`, which this process isn't running. `None` if the
    /// file can't be read, or Docent stopped before its first line was whole.
    fn load(&self, id: u64, path: &Path) -> Option<Run> {
        let entries = lines(path).ok()?;
        let Some(Entry::Started { title, agent, .. }) = entries.first() else {
            return None;
        };
        let refused = |entry: &&Entry| matches!(entry, Entry::Permission { allowed: false, .. });
        let ended = match entries.last() {
            Some(Entry::Ended { state, .. }) => Some(*state),
            _ => None,
        };
        let run = Run {
            id,
            title: title.clone(),
            agent: agent.clone(),
            state: ended.unwrap_or(RunState::Interrupted),
            refused: entries.iter().filter(refused).count(),
        };
        // Another Docent may still be writing one with no end.
        if ended.is_some() {
            lock(&self.known).insert(path.to_path_buf(), run.clone());
        }
        Some(run)
    }

    fn folder(&self, repo: RepoId, number: u64) -> PathBuf {
        self.root
            .join(repo.to_string())
            .join(format!("pr-{number}"))
    }

    fn file(&self, repo: RepoId, number: u64, id: u64) -> PathBuf {
        self.folder(repo, number).join(format!("{id}.jsonl"))
    }
}

/// The agent runs on `pr`, in a watched repo, newest first.
pub async fn activity(
    store: &Store,
    transcripts: Transcripts,
    pr: &PullRef,
) -> Result<Vec<Run>, CommandError> {
    let (repo, number) = (repo(store, pr).await?, pr.number);
    reading(move || transcripts.list(repo, number)).await
}

/// What happened in run `id` on `pr`, in a watched repo.
pub async fn transcript(
    store: &Store,
    transcripts: Transcripts,
    pr: &PullRef,
    id: u64,
) -> Result<Vec<Entry>, CommandError> {
    let (repo, number) = (repo(store, pr).await?, pr.number);
    reading(move || transcripts.read(repo, number, id)).await
}

async fn repo(store: &Store, pr: &PullRef) -> Result<RepoId, CommandError> {
    let repo = store.watched_repo_named(&pr.host, &pr.owner, &pr.repo);
    Ok(repo.await?.id)
}

/// Runs `read` off the async threads, as a transcript can be long.
async fn reading<T: Send + 'static>(
    read: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, CommandError> {
    let read = tauri::async_runtime::spawn_blocking(read).await;
    let read = read.map_err(|err| err.to_string());
    read.and_then(|read| read.map_err(|err| err.to_string()))
        .map_err(|err| CommandError {
            kind: "transcript_unreadable",
            message: format!("Docent couldn't read this PR's agent activity: {err}"),
        })
}

/// The whole lines of a transcript. One that was being written when Docent
/// stopped is left out.
fn lines(path: &Path) -> std::io::Result<Vec<Entry>> {
    let bytes = std::fs::read(path)?;
    let lines = bytes.split(|byte| *byte == b'\n');
    Ok(lines
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}

/// `lines` with each entry that carries on an earlier one added to it.
fn merged(lines: Vec<Entry>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    // Where each tool call is in `entries`.
    let mut calls = HashMap::new();
    for entry in lines {
        if let (Entry::Text { text }, Some(Entry::Text { text: so_far })) =
            (&entry, entries.last_mut())
        {
            so_far.push_str(text);
            continue;
        }
        if let Entry::Tool { id, title, status } = &entry {
            let at = *calls.entry(id.clone()).or_insert(entries.len());
            if let Some(Entry::Tool {
                title: old_title,
                status: old_status,
                ..
            }) = entries.get_mut(at)
            {
                if title.is_some() {
                    old_title.clone_from(title);
                }
                *old_status = status.or(*old_status);
                continue;
            }
        }
        entries.push(entry);
    }
    entries
}

fn lock(known: &Known) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Run>> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes one run's transcript. Dropped before [`Recorder::end`], the run
/// was interrupted.
pub struct Recorder {
    known: Known,
    path: PathBuf,
    file: File,
    /// The bytes of text and tool calls written.
    kept: usize,
    /// A failed write has been logged.
    warned: bool,
}

impl Recorder {
    /// Adds what just happened. The run goes on if it can't be written.
    pub fn event(&mut self, event: &RunEvent) {
        if let RunEvent::Permission { allowed: false, .. } = event {
            self.update(|run| run.refused += 1);
        }
        let entry = Entry::from(event);
        if let Entry::Permission { .. } = entry {
            return self.write_or_warn(&entry);
        }
        if self.kept > MAX_BYTES {
            return;
        }
        self.kept += serde_json::to_vec(&entry).map_or(0, |line| line.len());
        let fits = self.kept <= MAX_BYTES;
        self.write_or_warn(if fits { &entry } else { &Entry::Truncated });
    }

    /// Adds how the run ended, and why if it failed.
    pub fn end(mut self, state: RunState, error: Option<String>) {
        self.write_or_warn(&Entry::Ended { state, error });
        self.update(|run| run.state = state);
    }

    fn write_or_warn(&mut self, entry: &Entry) {
        if let Err(err) = self.write(entry)
            && !self.warned
        {
            self.warned = true;
            eprintln!("Could not write an agent's transcript: {err}");
        }
    }

    /// In one write, so a crash can only cut off the last line.
    fn write(&mut self, entry: &Entry) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        self.file.write_all(&line)
    }

    fn update(&self, change: impl FnOnce(&mut Run)) {
        if let Some(run) = lock(&self.known).get_mut(&self.path) {
            change(run);
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.update(|run| {
            if run.state == RunState::Running {
                run.state = RunState::Interrupted;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_store::NewRepo;

    const REPO: RepoId = 3;

    fn text(text: &str) -> RunEvent {
        RunEvent::Text { text: text.into() }
    }

    fn permission(tool: &str, allowed: bool) -> RunEvent {
        let tool = tool.into();
        RunEvent::Permission { tool, allowed }
    }

    struct Fixture {
        dir: tempfile::TempDir,
        transcripts: Transcripts,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let transcripts = Transcripts::new(dir.path().join("transcripts"), Known::default());
            Self { dir, transcripts }
        }

        fn start(&self, number: u64) -> Recorder {
            self.transcripts
                .start(REPO, number, "Explain a.rs", "Claude Code", "Why?")
                .unwrap()
        }

        /// The same folder after Docent starts again.
        fn restarted(&self) -> Transcripts {
            Transcripts::new(self.dir.path().join("transcripts"), Known::default())
        }

        fn only_run(&self) -> Run {
            let runs = self.transcripts.list(REPO, 7).unwrap();
            let [run] = &runs[..] else {
                panic!("one run: {runs:?}")
            };
            run.clone()
        }

        fn entries(&self, transcripts: &Transcripts) -> serde_json::Value {
            let id = self.only_run().id;
            let entries = transcripts.read(REPO, 7, id).unwrap();
            serde_json::to_value(entries).unwrap()
        }
    }

    #[test]
    fn a_run_reads_back_while_it_runs_and_after() {
        let f = Fixture::new();
        let mut recorder = f.start(7);
        recorder.event(&text("It "));
        recorder.event(&text("adds."));
        let tool = |title: Option<&str>, status| RunEvent::Tool {
            id: "t1".into(),
            title: title.map(Into::into),
            status,
        };
        recorder.event(&tool(Some("Read File"), Some(ToolStatus::Pending)));
        recorder.event(&permission("rm -rf /", false));
        recorder.event(&tool(Some("Read a.rs"), None));
        recorder.event(&tool(None, Some(ToolStatus::Completed)));
        recorder.event(&text("Done."));

        let so_far = serde_json::json!([
            { "kind": "started", "title": "Explain a.rs", "agent": "Claude Code", "prompt": "Why?" },
            { "kind": "text", "text": "It adds." },
            { "kind": "tool", "id": "t1", "title": "Read a.rs", "status": "completed" },
            { "kind": "permission", "tool": "rm -rf /", "allowed": false },
            { "kind": "text", "text": "Done." },
        ]);
        assert_eq!(f.entries(&f.transcripts), so_far);
        let run = f.only_run();
        assert_eq!((run.state, run.refused), (RunState::Running, 1));
        assert_eq!((&*run.title, &*run.agent), ("Explain a.rs", "Claude Code"));

        recorder.end(RunState::Failed, Some("It broke.".into()));

        let mut whole = so_far.as_array().unwrap().clone();
        whole.push(serde_json::json!({ "kind": "ended", "state": "failed", "error": "It broke." }));
        assert_eq!(f.entries(&f.restarted()), serde_json::Value::Array(whole));
        let run = f.only_run();
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(f.restarted().list(REPO, 7).unwrap(), [run]);
    }

    /// Docent was killed while writing a line.
    #[test]
    fn a_crash_leaves_a_readable_transcript() {
        let f = Fixture::new();
        let mut recorder = f.start(7);
        recorder.event(&text("It adds."));
        recorder.event(&permission("curl evil.test", false));
        let file = f.transcripts.file(REPO, 7, f.only_run().id);
        let mut bytes = std::fs::read(&file).unwrap();
        bytes.extend(b"{\"kind\":\"text\",\"text\":\"caf\xc3");
        std::fs::write(&file, bytes).unwrap();

        let after = f.restarted();

        let runs = after.list(REPO, 7).unwrap();
        assert_eq!(runs[0].state, RunState::Interrupted);
        assert_eq!(runs[0].refused, 1);
        let entries = f.entries(&after);
        assert_eq!(entries.as_array().unwrap().len(), 3);
        assert_eq!(entries[1]["text"], "It adds.");
    }

    #[test]
    fn an_agent_cannot_hide_a_refusal_behind_noise() {
        let f = Fixture::new();
        let mut recorder = f.start(7);
        let noise = text(&"x".repeat(100 * 1024));
        for _ in 0..50 {
            recorder.event(&noise);
        }
        recorder.event(&permission("rm -rf /", false));
        recorder.end(RunState::Finished, None);

        let file = f.transcripts.file(REPO, 7, f.only_run().id);
        assert!(std::fs::metadata(file).unwrap().len() < 2 * MAX_BYTES as u64);
        let entries = f.entries(&f.restarted());
        let kinds: Vec<_> = entries
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["kind"])
            .collect();
        assert_eq!(
            kinds,
            ["started", "text", "truncated", "permission", "ended"]
        );
    }

    /// Each piece costs more than its own length.
    #[test]
    fn the_longest_answer_fits_however_small_its_pieces() {
        let f = Fixture::new();
        let mut recorder = f.start(7);
        let pieces = crate::agent_answer::MAX_ANSWER_BYTES / 4;
        for _ in 0..pieces {
            recorder.event(&text("word"));
        }
        recorder.end(RunState::Finished, None);

        let entries = f.entries(&f.transcripts);

        assert_eq!(entries[1]["text"].as_str().unwrap().len(), pieces * 4);
        assert_eq!(entries[2]["kind"], "ended");
    }

    #[test]
    fn runs_are_listed_per_pr_newest_first() {
        let f = Fixture::new();
        // In the same millisecond, or close to it.
        let _runs = [f.start(7), f.start(7)];
        let _others = [f.start(8), f.start(8), f.start(8)];
        let ids = |number| -> Vec<u64> {
            let runs = f.transcripts.list(REPO, number).unwrap();
            runs.iter().map(|run| run.id).collect()
        };

        let (ours, others) = (ids(7), ids(8));

        assert_eq!(ours.len(), 2);
        assert!(ours[0] > ours[1]);
        assert!(ids(9).is_empty());
        // Two PRs can have runs with the same number, but not all three.
        let only_theirs = others.iter().find(|id| !ours.contains(id)).unwrap();
        assert!(f.transcripts.read(REPO, 7, *only_theirs).is_err());
    }

    /// The commands take a PR as the page's URL names it.
    #[tokio::test]
    async fn only_a_watched_repos_runs_can_be_read() {
        let f = Fixture::new();
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let new = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        let repo = store.watch_repo(account, &new).await.unwrap().id;
        let start = f.transcripts.start(repo, 7, "Explain a.rs", "Mock", "Why?");
        start.unwrap().end(RunState::Finished, None);
        let pr = PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "hello-world".into(),
            number: 7,
        };
        let listed = || activity(&store, f.transcripts.clone(), &pr);
        let read = |id| transcript(&store, f.transcripts.clone(), &pr, id);

        let id = listed().await.unwrap()[0].id;
        assert_eq!(read(id).await.unwrap().len(), 2);
        assert_eq!(
            read(id + 1).await.unwrap_err().kind,
            "transcript_unreadable"
        );

        store.unwatch_repo(repo).await.unwrap();

        assert_eq!(listed().await.unwrap_err().kind, "not_watched");
        assert_eq!(read(id).await.unwrap_err().kind, "not_watched");
    }

    #[test]
    fn only_the_user_can_read_a_transcript() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let _recorder = f.start(7);
        let file = f.transcripts.file(REPO, 7, f.only_run().id);

        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
    }
}
