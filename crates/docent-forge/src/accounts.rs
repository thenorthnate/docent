use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::github::{self, RepoName};
use crate::{
    ConnectError, Forge, ForgeRepo, GhCli, Host, HostFailure, ManualMove, NewReview,
    NewReviewComment, PullOrigin, PullOverview, PullRef, PullStates, PullThreads, RepoError,
    ReviewLifecycles, ReviewThread, Section, SectionPulls, ThreadComment, Token,
};

type ApiBase = Box<dyn Fn(&Host) -> String + Send + Sync>;

/// How long a startup reconnect waits for `gh` and the forge before giving
/// up on a host, so one unreachable host can't stall the app.
const RESTORE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long an inbox search waits for one host, across all its pages, so one
/// host that stops answering can't hide the others. A PR's overview gets the
/// same.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// A connected host as the UI sees it. It never holds the token.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AccountSummary {
    pub host: String,
    pub login: String,
    /// Why a remembered host failed to reconnect, or `None` when connected.
    pub error: Option<ConnectError>,
}

#[derive(Debug)]
struct Account {
    login: String,
    /// Shared so an API call can use it without holding the lock.
    token: Arc<Token>,
}

impl Account {
    fn summary(&self, host: &Host) -> AccountSummary {
        AccountSummary {
            host: host.as_str().to_string(),
            login: self.login.clone(),
            error: None,
        }
    }
}

/// A host the user connected: live with a token, or remembered from an
/// earlier launch but not reconnected.
#[derive(Debug)]
enum Connection {
    Connected(Account),
    Failed { login: String, error: ConnectError },
}

impl Connection {
    fn summary(&self, host: &Host) -> AccountSummary {
        match self {
            Self::Connected(account) => account.summary(host),
            Self::Failed { login, error } => AccountSummary {
                host: host.as_str().to_string(),
                login: login.clone(),
                error: Some(error.clone()),
            },
        }
    }
}

/// The user's forge hosts. Tokens are held in memory only. Which hosts are
/// connected is remembered by the caller (`docent-store`), never here.
pub struct Accounts {
    api_base: ApiBase,
    restore_timeout: Duration,
    request_timeout: Duration,
    by_host: Mutex<BTreeMap<Host, Connection>>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self::with_api_base(Host::api_base)
    }
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts")
            .field("by_host", &self.by_host)
            .finish_non_exhaustive()
    }
}

impl Accounts {
    /// Accounts whose API lives at `api_base(host)`. Tests point it at a mock.
    pub fn with_api_base(api_base: impl Fn(&Host) -> String + Send + Sync + 'static) -> Self {
        Self {
            api_base: Box::new(api_base),
            restore_timeout: RESTORE_TIMEOUT,
            request_timeout: REQUEST_TIMEOUT,
            by_host: Mutex::default(),
        }
    }

    /// Connects `host` with the token from `gh`, replacing any earlier
    /// connection to it. If the host is listed as failed, a new failure
    /// replaces its error, so the list shows the latest one.
    pub async fn connect(&self, host: &str, gh: &GhCli) -> Result<AccountSummary, ConnectError> {
        let host = Host::parse(host)?;
        let result = self.connect_parsed(&host, gh).await;
        if let Err(err) = &result
            && let Some(Connection::Failed { error, .. }) = self.lock().get_mut(&host)
        {
            *error = err.clone();
        }
        result
    }

    async fn connect_parsed(
        &self,
        host: &Host,
        gh: &GhCli,
    ) -> Result<AccountSummary, ConnectError> {
        let host = host.clone();
        let token = gh.token(&host).await?;
        let login = github::current_login(&host, &(self.api_base)(&host), &token).await?;
        let connection = Connection::Connected(Account {
            login,
            token: Arc::new(token),
        });
        let summary = connection.summary(&host);
        self.lock().insert(host, connection);
        Ok(summary)
    }

    /// How long an inbox search waits for each host. Tests shorten it.
    pub fn with_request_timeout(self, timeout: Duration) -> Self {
        Self {
            request_timeout: timeout,
            ..self
        }
    }

    /// How long [`Accounts::restore`] waits for `gh` and the forge before
    /// giving up on a host. Tests shorten it.
    pub fn with_restore_timeout(self, timeout: Duration) -> Self {
        Self {
            restore_timeout: timeout,
            ..self
        }
    }

    /// Reconnects a host remembered from an earlier launch, with a fresh
    /// token from `gh`. If that fails, the host stays listed under `login`
    /// with the error, so the user sees it and can reconnect.
    ///
    /// `host` comes from disk, so it is parsed like typed input: a host that
    /// isn't a plain host name never reaches `gh` and isn't listed.
    pub async fn restore(
        &self,
        host: &str,
        login: &str,
        gh: &GhCli,
    ) -> Result<AccountSummary, ConnectError> {
        let host = Host::parse(host)?;
        // On timeout the connect is dropped, which kills `gh` if it's running.
        let err = match tokio::time::timeout(self.restore_timeout, self.connect_parsed(&host, gh))
            .await
        {
            Ok(Ok(summary)) => return Ok(summary),
            Ok(Err(err)) => err,
            Err(_) => ConnectError::Unreachable {
                host: host.as_str().to_string(),
                reason: format!(
                    "no answer from `gh` or the server within {} seconds",
                    self.restore_timeout.as_secs()
                ),
            },
        };
        let mut by_host = self.lock();
        // A live connection made meanwhile wins over the failed restore.
        if !matches!(by_host.get(&host), Some(Connection::Connected(_))) {
            by_host.insert(
                host,
                Connection::Failed {
                    login: login.to_string(),
                    error: err.clone(),
                },
            );
        }
        Err(err)
    }

    /// Looks `repo` up on `host` with that host's token, to confirm it exists
    /// and get its canonical name.
    pub async fn lookup_repo(&self, host: &str, repo: &RepoName) -> Result<ForgeRepo, RepoError> {
        let host = Host::parse(host)?;
        let (account, token) = self.connected(&host)?;
        match github::repo(&host, &(self.api_base)(&host), &token, repo).await {
            Ok(found) => Ok(ForgeRepo {
                account,
                owner: found.owner_login().to_string(),
                name: found.name,
                default_branch: found.default_branch,
            }),
            Err(github::ApiError::NotFound) => Err(RepoError::NotFound {
                host: host.as_str().to_string(),
                repo: repo.to_string(),
            }),
            Err(github::ApiError::Connect(err)) => Err(err.into()),
        }
    }

    /// Runs `fetch` for PR `number` in `repo` on connected `host`, with the
    /// request timeout. A 404 means the PR isn't there, or the token can't
    /// see it.
    async fn ask_about_pull<T, Fut>(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        fetch: impl FnOnce(Host, String, Arc<Token>) -> Fut,
    ) -> Result<T, RepoError>
    where
        Fut: Future<Output = Result<T, github::ApiError>>,
    {
        let host = Host::parse(host)?;
        let (_, token) = self.connected(&host)?;
        let api_base = (self.api_base)(&host);
        let fetch = fetch(host.clone(), api_base, token);
        match tokio::time::timeout(self.request_timeout, fetch).await {
            Ok(Ok(found)) => Ok(found),
            Ok(Err(github::ApiError::NotFound)) => Err(RepoError::PullNotFound {
                host: host.as_str().to_string(),
                repo: repo.to_string(),
                number,
            }),
            Ok(Err(github::ApiError::Connect(err))) => Err(err.into()),
            Err(_) => Err(ConnectError::Unreachable {
                host: host.as_str().to_string(),
                reason: "no answer in time".to_string(),
            }
            .into()),
        }
    }

    /// Runs `fetch` once for each host in `pulls`, with the host, its API
    /// base, token and login, and its PRs, within the request timeout. Gives
    /// what the hosts answered, and the hosts that couldn't be asked.
    async fn ask_by_host<'p, T, Fut>(
        &self,
        pulls: &'p [PullRef],
        fetch: impl Fn(Host, String, Arc<Token>, String, Vec<&'p PullRef>) -> Fut,
    ) -> (Vec<T>, Vec<HostFailure>)
    where
        Fut: Future<Output = Result<Vec<T>, ConnectError>>,
    {
        let mut by_host: BTreeMap<&str, Vec<&PullRef>> = BTreeMap::new();
        for pull in pulls {
            by_host.entry(&pull.host).or_default().push(pull);
        }
        let (mut found, mut failures) = (Vec::new(), Vec::new());
        for (host_name, pulls) in by_host {
            let unreachable = |reason: &str| ConnectError::Unreachable {
                host: host_name.to_string(),
                reason: reason.to_string(),
            };
            // Copied out, so no lock is held across the API call.
            let account = Host::parse(host_name).and_then(|host| match self.lock().get(&host) {
                Some(Connection::Connected(account)) => {
                    let (login, token) = (account.login.clone(), Arc::clone(&account.token));
                    Ok((host, login, token))
                }
                Some(Connection::Failed { error, .. }) => Err(error.clone()),
                None => Err(unreachable("it isn't connected")),
            });
            let answer = match account {
                Ok((host, login, token)) => {
                    let api_base = (self.api_base)(&host);
                    let fetch = fetch(host, api_base, token, login, pulls);
                    tokio::time::timeout(self.request_timeout, fetch)
                        .await
                        .unwrap_or_else(|_| Err(unreachable("no answer in time")))
                }
                Err(err) => Err(err),
            };
            match answer {
                Ok(answer) => found.extend(answer),
                Err(error) => failures.push(HostFailure {
                    host: host_name.to_string(),
                    error,
                }),
            }
        }
        (found, failures)
    }

    /// The account and token for `host`, if it is connected. The token is
    /// shared, so no lock is held across an API call.
    fn connected(&self, host: &Host) -> Result<(AccountSummary, Arc<Token>), RepoError> {
        let by_host = self.lock();
        let Some(Connection::Connected(account)) = by_host.get(host) else {
            return Err(RepoError::NotConnected(host.as_str().to_string()));
        };
        Ok((account.summary(host), Arc::clone(&account.token)))
    }

    /// The user's hosts, sorted by host name. A host that failed to
    /// reconnect carries its error.
    pub fn list(&self) -> Vec<AccountSummary> {
        self.lock()
            .iter()
            .map(|(host, connection)| connection.summary(host))
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<Host, Connection>> {
        // The map is only ever replaced whole-entry, so it stays consistent
        // even if a holder panicked.
        self.by_host.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Forge for Accounts {
    async fn search_sections(
        &self,
        sections: &[Section],
        moved: &[ManualMove],
    ) -> Vec<SectionPulls> {
        let mut found = vec![SectionPulls::default(); sections.len()];
        // Copy what each host needs, so no lock is held across an API call.
        type Login = (String, Arc<Token>);
        let hosts: Vec<(Host, Result<Login, ConnectError>)> = self
            .lock()
            .iter()
            .map(|(host, connection)| {
                let account = match connection {
                    Connection::Connected(account) => {
                        Ok((account.login.clone(), Arc::clone(&account.token)))
                    }
                    Connection::Failed { error, .. } => Err(error.clone()),
                };
                (host.clone(), account)
            })
            .collect();
        for (host, account) in hosts {
            let results = match account {
                Ok((login, token)) => {
                    let api_base = (self.api_base)(&host);
                    let deadline = tokio::time::Instant::now() + self.request_timeout;
                    let moved: Vec<&ManualMove> = moved
                        .iter()
                        .filter(|m| m.pull.host.eq_ignore_ascii_case(host.as_str()))
                        .collect();
                    github::search(&host, &api_base, &token, &login, sections, &moved, deadline)
                        .await
                }
                Err(error) => sections.iter().map(|_| Err(error.clone())).collect(),
            };
            for (found, result) in found.iter_mut().zip(results) {
                match result {
                    Ok(host_pulls) => {
                        if host_pulls.incomplete {
                            found.incomplete.push(host.as_str().to_string());
                        }
                        found.pulls.extend(host_pulls.pulls);
                    }
                    Err(error) => found.failures.push(HostFailure {
                        host: host.as_str().to_string(),
                        error,
                    }),
                }
            }
        }
        found
    }

    async fn pull_overview(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullOverview, RepoError> {
        let (account, _) = self.connected(&Host::parse(host)?)?;
        let login = account.login.as_str();
        self.ask_about_pull(host, repo, number, |host, api_base, token| async move {
            github::pull_overview(&host, &api_base, &token, login, repo, number).await
        })
        .await
    }

    async fn pull_origin(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullOrigin, RepoError> {
        self.ask_about_pull(host, repo, number, |host, api_base, token| async move {
            github::pull_origin(&host, &api_base, &token, repo, number).await
        })
        .await
    }

    async fn review_threads(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullThreads, RepoError> {
        self.ask_about_pull(host, repo, number, |host, api_base, token| async move {
            github::review_threads(&host, &api_base, &token, repo, number).await
        })
        .await
    }

    async fn submit_review(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        review: &NewReview,
    ) -> Result<(), RepoError> {
        let submitted = self
            .ask_about_pull(host, repo, number, |host, api_base, token| async move {
                github::submit_review(&host, &api_base, &token, repo, number, review).await
            })
            .await?;
        match submitted {
            github::Submitted::Accepted => Ok(()),
            github::Submitted::PendingReview => Err(RepoError::PendingReview {
                host: host.to_string(),
                repo: repo.to_string(),
                number,
            }),
            github::Submitted::Rejected => Err(RepoError::ReviewRejected(host.to_string())),
        }
    }

    async fn post_comment(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        commit_sha: &str,
        comment: &NewReviewComment,
    ) -> Result<ReviewThread, RepoError> {
        self.ask_about_pull(host, repo, number, |host, api_base, token| async move {
            github::post_comment(&host, &api_base, &token, repo, number, commit_sha, comment).await
        })
        .await?
        .ok_or_else(|| RepoError::PendingReview {
            host: host.to_string(),
            repo: repo.to_string(),
            number,
        })
    }

    async fn reply_to_thread(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        comment_id: u64,
        body: &str,
    ) -> Result<ThreadComment, RepoError> {
        self.ask_about_pull(host, repo, number, |host, api_base, token| async move {
            github::reply_to_thread(&host, &api_base, &token, repo, number, comment_id, body).await
        })
        .await
    }

    async fn pull_states(&self, pulls: &[PullRef]) -> PullStates {
        let (states, failures) = self
            .ask_by_host(pulls, |host, api_base, token, _, pulls| async move {
                github::pull_states(&host, &api_base, &token, &pulls).await
            })
            .await;
        // Back in the order asked, across hosts.
        let order: std::collections::HashMap<&PullRef, usize> = pulls
            .iter()
            .enumerate()
            .map(|(i, pull)| (pull, i))
            .collect();
        let mut found = PullStates { states, failures };
        found
            .states
            .sort_by_key(|(pull, _)| order.get(pull).copied());
        found
    }

    async fn review_lifecycles(&self, pulls: &[PullRef], moved: &[ManualMove]) -> ReviewLifecycles {
        let (pulls, failures) = self
            .ask_by_host(pulls, |host, api_base, token, login, pulls| async move {
                github::stages(&host, &api_base, &token, &login, &pulls, moved).await
            })
            .await;
        ReviewLifecycles { pulls, failures }
    }
}
