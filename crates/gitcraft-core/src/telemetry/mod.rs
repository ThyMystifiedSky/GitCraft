//! Process-local participation. Only typed observations can cross this boundary.
mod state;
#[cfg(test)]
mod tests;
mod transport;

use serde::Serialize;
use state::{Choice, State};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};
use transport::{Http, Provider, BATCH};

// Release gate. No environment, profile, repository or CLI can supply an endpoint.
const PRODUCTION: Option<Provider> = None;
const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    ".",
    env!("CARGO_PKG_VERSION_PATCH")
);
const QUEUE: usize = 32;
const BUDGET: usize = 24;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    AppFirstLaunch,
    AppLaunched,
    AppSessionStarted,
    AppSessionEnded,
    AppUpdated,
    AppShutdown,
    RepositoryOpened,
    RepositoryOpenFailed,
    RepositoryCloned,
    RepositoryCloneFailed,
    RepositoryInitialized,
    RepositoryInitFailed,
    WorkspaceCreated,
    WorkspaceOpened,
    SampleRepositoryOpened,
    CommitCreated,
    BranchCreated,
    BranchDeleted,
    BranchCheckedOut,
    RemoteFetched,
    RemotePulled,
    RemotePushed,
    MergeCompleted,
    RebaseCompleted,
    CherryPickCompleted,
    StashCreated,
    StashApplied,
    TagCreated,
    WorktreeCreated,
    WorktreeRemoved,
    GitOperationFailed,
    FetchFailed,
    PullFailed,
    PushFailed,
    DiffViewed,
    FileHistoryOpened,
    TerminalOpened,
    PullRequestOpened,
    IssueOpened,
    AiCompleted,
    AiFailed,
    ProviderGithub,
    ProviderGitlab,
    ProviderBitbucket,
    ProviderAzure,
    ProviderGitea,
    ProviderForgejo,
    ProviderCodeberg,
    BlameOpened,
    UndoCompleted,
    RedoCompleted,
    ConflictEditorOpened,
    InteractiveRebaseStarted,
    MergeStarted,
    RebaseStarted,
}

#[derive(Clone, Copy, Serialize)]
enum Bucket {
    #[serde(rename = "under_100ms")]
    Instant,
    #[serde(rename = "100ms_to_1s")]
    Short,
    #[serde(rename = "1s_to_10s")]
    Medium,
    #[serde(rename = "10s_to_1m")]
    Long,
    #[serde(rename = "1m_to_1h")]
    Minutes,
    #[serde(rename = "over_1h")]
    Hours,
}

impl From<Duration> for Bucket {
    fn from(value: Duration) -> Self {
        match value.as_millis() {
            0..100 => Self::Instant,
            100..1000 => Self::Short,
            1000..10000 => Self::Medium,
            10000..60000 => Self::Long,
            60000..3600000 => Self::Minutes,
            _ => Self::Hours,
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    event: Event,
    duration: Option<Bucket>,
}

struct Session {
    owner: state::Lock,
    start: Instant,
    seen: Mutex<HashSet<Event>>,
    queue: mpsc::Sender<Sample>,
    worker: JoinHandle<()>,
}

impl Session {
    fn send(&self, event: Event, duration: Option<Duration>) {
        if self.queue.is_closed() {
            return;
        }
        let Ok(mut seen) = self.seen.try_lock() else {
            return;
        };
        // Long, active sessions must still be eligible for duration reporting.
        let limit = match event {
            Event::AppSessionEnded | Event::AppShutdown => BUDGET,
            _ => BUDGET - 2,
        };
        if seen.len() >= limit || !seen.insert(event) {
            return;
        }
        let _ = self.queue.try_send(Sample {
            event,
            duration: duration.map(Bucket::from),
        });
    }
}

pub struct Telemetry {
    dir: Option<PathBuf>,
    primary: bool,
    managed: bool,
    provider: Option<Provider>,
    saved: State,
    checked: Instant,
    generation: u64,
    session: Option<Session>,
    blocked: bool,
}

impl Telemetry {
    pub fn open(settings: Option<PathBuf>, primary: bool) -> Self {
        let disabled = std::env::var_os("GITCRAFT_TELEMETRY_DISABLED").is_some_and(|v| v == "1");
        Self::init(settings, primary, disabled, PRODUCTION)
    }

    fn init(
        settings: Option<PathBuf>,
        primary: bool,
        managed: bool,
        provider: Option<Provider>,
    ) -> Self {
        let dir = settings.and_then(|p| p.parent().map(PathBuf::from));
        let saved = dir.as_deref().map(State::read).unwrap_or_default();
        let mut result = Self {
            dir,
            primary,
            managed,
            provider: provider.filter(|p| p.valid()),
            saved,
            checked: Instant::now(),
            generation: 0,
            session: None,
            blocked: false,
        };
        result.start(true);
        result
    }

    pub fn available(&self) -> bool {
        self.provider.is_some()
    }
    pub fn dashboard(&self) -> Option<&'static str> {
        let link = self.provider?.dashboard?;
        let url = url::Url::parse(link).ok()?;
        (url.scheme() == "https"
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none())
        .then_some(link)
    }

    fn choice(&self) -> Choice {
        // An unconfigured preview never issued an ID. Only a new, explicit
        // confirmation in a configured build may enroll such an installation.
        // Keep the original state intact for compare-and-swap on save.
        match self.saved.choice {
            Choice::Enabled if self.available() && self.saved.id.is_none() => Choice::Pending,
            choice => choice,
        }
    }
    pub fn pending(&self) -> bool {
        self.primary && self.undecided()
    }
    pub fn undecided(&self) -> bool {
        self.dir.is_some() && !self.managed && self.choice() == Choice::Pending
    }
    pub fn enabled(&self) -> bool {
        self.choice() == Choice::Enabled
    }
    pub fn managed(&self) -> bool {
        self.managed
    }

    fn stop(&mut self) {
        if let Some(old) = self.session.take() {
            old.worker.abort();
        }
    }

    fn save(&mut self, next: State) -> bool {
        self.stop();
        let Some(dir) = &self.dir else { return false };
        let Ok(committed) = self.saved.replace(dir, &next) else {
            self.blocked = true;
            self.saved = State::read(dir);
            return false;
        };
        self.blocked = false;
        self.saved = committed;
        self.start(false);
        true
    }

    pub fn choose(&mut self, enable: bool) -> bool {
        if self.managed {
            return false;
        }
        let mut next = State {
            choice: if enable {
                Choice::Enabled
            } else {
                Choice::Disabled
            },
            ..State::default()
        };
        if self.available() && enable {
            let Some(id) = state::random_id() else {
                return false;
            };
            next.id = Some(id);
        }
        next.version = self.saved.version.clone();
        self.save(next)
    }

    pub fn reset_id(&mut self) -> bool {
        if !self.enabled() || !self.available() || self.managed {
            return false;
        }
        self.choose(true)
    }

    /// Called during normal UI updates. No dedicated polling thread or timer.
    pub fn refresh(&mut self) {
        if self.managed || self.checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        let Some(dir) = &self.dir else { return };
        self.checked = Instant::now();
        let current = State::read(dir);
        if current != self.saved {
            self.stop();
            self.saved = current;
        }
        // A competing primary or a draining worker can release the lock
        // without changing the preference. Never restart a stopped sender
        // (e.g. after a 429) while its session still exists.
        if self.session.is_none() {
            self.start(false);
        }
    }

    fn start(&mut self, launch: bool) {
        if !self.enabled() || self.managed || !self.primary || self.blocked {
            return;
        }
        let (Some(provider), Some(dir)) = (self.provider, self.dir.clone()) else {
            return;
        };
        // Theme-specific standalone launches may bypass the normal app handoff.
        let Ok(owner) = State::lock(&dir, "telemetry-session.lock") else {
            return;
        };
        let first = self.saved.version.is_none();
        let changed = self.saved.version.as_deref() != Some(VERSION);
        if changed {
            let mut next = self.saved.clone();
            next.version = Some(VERSION.into());
            let Ok(committed) = self.saved.replace(&dir, &next) else {
                return;
            };
            self.saved = committed;
        }
        let Some(id) = self.saved.id.clone() else {
            return;
        };
        let expected = self.saved.clone();
        let (queue, rx) = mpsc::channel(QUEUE);
        let worker = crate::runtime().spawn(async move {
            let limit = if provider.public_client_id.is_some() {
                1
            } else {
                BATCH
            };
            if let Some(http) = Http::new(provider, id) {
                transport::deliver(http, rx, dir, expected, limit, Duration::from_secs(2)).await;
            }
        });
        self.generation += 1;
        self.session = Some(Session {
            owner,
            start: Instant::now(),
            seen: Mutex::default(),
            queue,
            worker,
        });
        if first {
            self.record(Event::AppFirstLaunch);
        } else if changed && launch {
            // Never reconstruct an update during a period of nonparticipation.
            self.record(Event::AppUpdated);
        }
        if launch || first {
            self.record(Event::AppLaunched);
        }
        self.record(Event::AppSessionStarted);
    }

    pub fn ticket(&self) -> Option<u64> {
        self.session
            .as_ref()
            .filter(|s| !s.queue.is_closed())
            .map(|_| self.generation)
    }

    /// Capture a ticket at dispatch. Completion from before consent or an
    /// earlier session must not be attributed to a new session.
    pub fn finish(&self, ticket: Option<u64>, event: Event, duration: Option<Duration>) {
        if ticket == Some(self.generation) {
            if let Some(session) = &self.session {
                session.send(event, duration);
            }
        }
    }

    pub fn record(&self, event: Event) {
        self.finish(self.ticket(), event, None)
    }
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        // Dropping the last sender wakes the worker. Never join it on exit.
        if let Some(session) = self.session.take() {
            session.send(Event::AppSessionEnded, Some(session.start.elapsed()));
            session.send(Event::AppShutdown, None);
            // Keep exclusive ownership only while draining. Never hold up
            // shutdown, or allow retries to keep a retired session alive.
            let Session {
                owner,
                mut worker,
                queue,
                ..
            } = session;
            drop(queue);
            crate::runtime().spawn(async move {
                if tokio::time::timeout(Duration::from_millis(500), &mut worker)
                    .await
                    .is_err()
                {
                    worker.abort();
                    let _ = worker.await;
                }
                drop(owner);
            });
        }
    }
}
