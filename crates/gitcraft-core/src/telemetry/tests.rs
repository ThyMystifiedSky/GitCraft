use super::*;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use transport::{Channel, Outcome, Transport};

fn fixture() -> (tempfile::TempDir, Option<PathBuf>) {
    let root = tempfile::tempdir().unwrap();
    let settings = root.path().join("settings.json");
    fs::write(
        &settings,
        br#"{"tabs":["old"],"settings":{"theme":"light"},"workspaces":["original"]}"#,
    )
    .unwrap();
    (root, Some(settings))
}

fn local(listener: &TcpListener) -> Provider {
    Provider {
        endpoint: Box::leak(
            format!("http://{}/capture", listener.local_addr().unwrap()).into_boxed_str(),
        ),
        public_client_id: None,
        dashboard: None,
        channel: Channel::Test,
    }
}

#[test]
fn upgrades_preserve_settings_and_missing_or_invalid_is_pending() {
    let (root, path) = fixture();
    let original = fs::read(path.as_ref().unwrap()).unwrap();
    assert!(!Telemetry::open(None, true).pending());
    for invalid in [
        "",
        "true",
        r#"{"choice":"enabled"}"#,
        r#"{"disclosure":0,"choice":"enabled"}"#,
        r#"{"disclosure":1,"choice":"enabled","id":"secret-path"}"#,
    ] {
        if !invalid.is_empty() {
            fs::write(root.path().join("telemetry.json"), invalid).unwrap();
        }
        let prefs = Telemetry::init(path.clone(), true, false, None);
        assert!(prefs.pending() && !prefs.enabled() && prefs.ticket().is_none());
    }
    let mut prefs = Telemetry::init(path.clone(), true, false, None);
    assert!(prefs.choose(false));
    let mut prefs = Telemetry::init(path.clone(), true, false, None);
    assert!(!prefs.pending() && !prefs.enabled());
    assert!(prefs.choose(true));
    let prefs = Telemetry::init(path.clone(), true, false, PRODUCTION);
    assert!(prefs.enabled() && !prefs.available() && prefs.ticket().is_none());
    assert!(prefs.saved.id.is_none());
    assert_eq!(original, fs::read(path.unwrap()).unwrap());
}

#[test]
fn audit_preview_opt_in_cannot_authorize_future_collection() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Some(local(&listener));
    let mut preview = Telemetry::init(path.clone(), true, false, None);
    assert!(preview.choose(true));
    let mut live = Telemetry::init(path.clone(), true, false, provider);
    assert!(live.pending() && !live.enabled() && live.ticket().is_none());
    assert!(State::read(root.path()).id.is_none());
    assert!(live.choose(true) && live.ticket().is_some());
    assert!(live.choose(false));
    let live = Telemetry::init(path, true, false, provider);
    assert!(!live.pending() && !live.enabled() && live.ticket().is_none());
}

#[test]
fn heavy_feature_use_leaves_room_for_both_closing_events() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut t = Telemetry::init(path, true, false, Some(local(&listener)));
    assert!(t.choose(true));
    use Event::*;
    for event in [
        RepositoryOpened,
        RepositoryCloned,
        RepositoryInitialized,
        WorkspaceCreated,
        WorkspaceOpened,
        CommitCreated,
        BranchCreated,
        BranchDeleted,
        BranchCheckedOut,
        RemoteFetched,
        RemotePulled,
        RemotePushed,
        MergeCompleted,
        RebaseCompleted,
        StashCreated,
        StashApplied,
        DiffViewed,
        FileHistoryOpened,
        TagCreated,
        TerminalOpened,
        WorktreeCreated,
        WorktreeRemoved,
        AppSessionEnded,
        AppShutdown,
    ] {
        t.record(event);
    }
    let session = t.session.as_ref().unwrap();
    let seen = session.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), BUDGET);
    assert!(seen.contains(&AppSessionEnded) && seen.contains(&AppShutdown));
    t.stop();
}

#[test]
fn audit_standalone_can_take_over_without_replaying_a_launch() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Some(local(&listener));
    let mut owner = Telemetry::init(path.clone(), true, false, provider);
    assert!(owner.choose(true));
    let mut other = Telemetry::init(path, true, false, provider);
    assert!(other.ticket().is_none());
    owner.stop();
    other.checked -= Duration::from_secs(2);
    other.refresh();
    let session = other.session.as_ref().expect("ownership should transfer");
    assert!(!session.seen.lock().unwrap().contains(&Event::AppLaunched));
    other.stop();
}

#[test]
fn audit_unsafe_dashboard_is_never_exposed() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    for dashboard in [
        "file:///tmp/data",
        "javascript:void(0)",
        "https://user:pass@example.invalid",
        "http://example.invalid",
    ] {
        let provider = Provider {
            dashboard: Some(dashboard),
            ..local(&listener)
        };
        assert!(Telemetry::init(path.clone(), true, false, Some(provider))
            .dashboard()
            .is_none());
    }
}

#[test]
fn invalid_endpoints_and_managed_or_secondary_processes_cannot_start() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = local(&listener);
    for endpoint in [
        "",
        "http://example.invalid",
        "https://name:pass@example.invalid",
        "file:///tmp",
        "https://example.invalid/?secret",
    ] {
        assert!(!Provider {
            endpoint,
            channel: Channel::Stable,
            ..provider
        }
        .valid());
    }
    assert!(!Provider {
        public_client_id: Some(""),
        ..provider
    }
    .valid());
    let mut before = Telemetry::init(path.clone(), true, false, None);
    assert!(before.choose(true));
    let mut managed = Telemetry::init(path.clone(), true, true, Some(provider));
    assert!(managed.managed() && !managed.pending() && managed.ticket().is_none());
    assert!(!managed.choose(true) && !managed.reset_id());
    let other = Telemetry::init(path, false, false, Some(provider));
    assert!(other.ticket().is_none() && !other.pending());
}

#[test]
fn stale_refusal_keeps_the_committed_version_for_immediate_reenable() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Some(local(&listener));
    let mut stale = Telemetry::init(path.clone(), false, false, provider);
    let mut active = Telemetry::init(path, true, false, provider);
    assert!(active.choose(true));
    assert!(stale.choose(false));
    assert!(stale.saved == State::read(root.path()));
    assert!(stale.choose(true));
    active.stop();
}

#[test]
fn stale_windows_cannot_overwrite_a_decline_and_reset_rotates_tickets() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Some(local(&listener));
    let mut t = Telemetry::init(path.clone(), true, false, provider);
    assert!(t.choose(true));
    let id = t.saved.id.clone().unwrap();
    assert_eq!(id.len(), 32);
    assert!(Telemetry::init(path.clone(), true, false, provider)
        .ticket()
        .is_none());
    let mut stale = Telemetry::init(path.clone(), false, false, provider);
    let mut other = Telemetry::init(path.clone(), false, false, provider);
    assert_eq!(other.saved.id.as_deref(), Some(id.as_str()));
    let ticket = t.ticket();
    assert!(t.reset_id());
    assert_ne!(t.saved.id.as_deref(), Some(id.as_str()));
    t.finish(ticket, Event::PushFailed, None);
    let seen = t.session.as_ref().unwrap().seen.lock().unwrap().clone();
    assert!(!seen.contains(&Event::PushFailed) && !seen.contains(&Event::AppFirstLaunch));
    assert!(!other.reset_id());
    assert!(stale.choose(false));
    assert!(!t.reset_id());
    assert!(t.ticket().is_none() && State::read(root.path()).id.is_none());
    assert!(!Telemetry::init(path, true, false, provider).pending());
}

#[test]
fn public_client_uses_one_envelope_and_stops_on_rate_limit() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Provider {
        public_client_id: Some("fixture"),
        ..local(&listener)
    };
    let mut t = Telemetry::init(path, true, false, Some(provider));
    assert!(t.choose(true));
    let (headers, body) = read_request(&listener, 429);
    assert!(headers
        .to_lowercase()
        .contains("openpanel-client-id: fixture"));
    assert!(!headers.contains("secret") && !headers.contains("x-client-ip"));
    assert_eq!(body["payload"]["name"], "app_first_launch");
    let queue = &t.session.as_ref().unwrap().queue;
    crate::runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(3), queue.closed())
            .await
            .unwrap()
    });
    assert!(listener.accept().is_err());
    assert!(t.ticket().is_none());
}

#[test]
fn restart_keeps_identity_and_distinguishes_updates_from_new_installations() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Some(local(&listener));
    let mut t = Telemetry::init(path.clone(), true, false, provider);
    assert!(t.choose(true));
    let previous = t.saved.clone();
    t.stop();
    let mut upgraded = previous.clone();
    upgraded.version = Some("0.0.0".into());
    previous.replace(root.path(), &upgraded).unwrap();
    let mut t = Telemetry::init(path.clone(), true, false, provider);
    assert_eq!(previous.id, t.saved.id);
    let events = t.session.as_ref().unwrap().seen.lock().unwrap().clone();
    assert!(events.contains(&Event::AppUpdated) && !events.contains(&Event::AppFirstLaunch));
    t.stop();
    let mut t = Telemetry::init(path, true, false, provider);
    let events = t.session.as_ref().unwrap().seen.lock().unwrap().clone();
    assert!(!events.contains(&Event::AppUpdated) && !events.contains(&Event::AppFirstLaunch));
    assert_eq!(previous.id, t.saved.id);
    t.stop();
}

#[test]
fn temporary_outage_and_timeout_do_not_become_permanent_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let http = Http::new(local(&listener), state::random_id().unwrap()).unwrap();
    let send = || {
        crate::runtime().block_on(http.send(&[Sample {
            event: Event::RemoteFetched,
            duration: None,
        }]))
    };
    let responding = listener.try_clone().unwrap();
    let server = std::thread::spawn(move || read_request(&responding, 503));
    assert!(matches!(send(), Outcome::Retry));
    server.join().unwrap();
    // The listener accepts a TCP connection but no application answers.
    assert!(matches!(send(), Outcome::Retry));
    drop(listener);
    assert!(matches!(send(), Outcome::Retry));
}

#[test]
fn stalled_server_does_not_block_revocation_or_retry_after_it() {
    let (_root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider = Provider {
        public_client_id: Some("fixture"),
        ..local(&listener)
    };
    let mut t = Telemetry::init(path, true, false, Some(provider));
    assert!(t.choose(true));
    listener.set_nonblocking(true).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let (_hung, _) = loop {
        if let Ok(connection) = listener.accept() {
            break connection;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    };
    let queue = t.session.as_ref().unwrap().queue.clone();
    assert!(t.choose(false));
    crate::runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(2), queue.closed())
            .await
            .unwrap()
    });
    assert!(listener.accept().is_err());
}

#[test]
fn shutdown_drains_with_exclusive_ownership_and_a_deadline() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut t = Telemetry::init(path, true, false, Some(local(&listener)));
    assert!(t.choose(true));
    let sender = t.session.as_ref().unwrap().queue.clone();
    drop(t);
    assert!(State::lock(root.path(), "telemetry-session.lock").is_err());
    crate::runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(3), sender.closed())
            .await
            .unwrap();
    });
    let until = Instant::now() + Duration::from_secs(2);
    while State::lock(root.path(), "telemetry-session.lock").is_err() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_request(listener: &TcpListener, status: u16) -> (String, serde_json::Value) {
    let until = Instant::now() + Duration::from_secs(10);
    listener.set_nonblocking(true).unwrap();
    let mut stream = loop {
        if let Ok((s, _)) = listener.accept() {
            break s;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut headers).unwrap() > 0);
    }
    let n = headers
        .to_ascii_lowercase()
        .lines()
        .find_map(|l| {
            l.strip_prefix("content-length: ")
                .and_then(|v| v.parse::<usize>().ok())
        })
        .unwrap();
    let mut buf = vec![0; n];
    reader.read_exact(&mut buf).unwrap();
    stream
        .write_all(match status {
            200 => b"HTTP/1.1 200 OK\r\n",
            401 => b"HTTP/1.1 401 Unauthorized\r\n",
            429 => b"HTTP/1.1 429 Too Many Requests\r\n",
            503 => b"HTTP/1.1 503 Service Unavailable\r\n",
            _ => unreachable!(),
        })
        .unwrap();
    stream
        .write_all(b"Content-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    (headers, serde_json::from_slice(&buf).unwrap())
}

#[test]
fn loopback_only_sends_confirmed_allowlisted_batches_and_never_backfills() {
    let (root, path) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let provider = Some(local(&listener));
    let mut t = Telemetry::init(path.clone(), true, false, provider);
    t.record(Event::AppLaunched);
    assert!(t.ticket().is_none() && t.choose(false));
    t.record(Event::RepositoryInitFailed);
    assert!(t.ticket().is_none() && listener.accept().is_err());
    assert!(t.choose(true));
    let ticket = t.ticket();
    let repo = root.path().join("sensitive-repository");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", repo.join("empty-global"))
            .args([
                "-c",
                "user.name=sensitive-author",
                "-c",
                "user.email=sensitive@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    git(&["init", "-b", "sensitive-branch"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://sensitive-host.invalid/sensitive-org/project",
    ]);
    fs::write(repo.join("sensitive-file"), "sensitive-content").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "sensitive-message"]);
    for _ in 0..100 {
        t.finish(
            ticket,
            Event::CommitCreated,
            Some(Duration::from_millis(34)),
        );
    }
    let (headers, mut batch) = read_request(&listener, 200);
    if batch.as_array().unwrap().len() == 3 {
        batch = read_request(&listener, 200).1;
    }
    let text = format!("{headers}{batch}");
    assert!(
        !text.contains("sensitive")
            && !text.contains("client-secret")
            && !text.contains("repository_init_failed")
    );
    assert_eq!(text.matches("commit_created").count(), 1);
    for item in batch.as_array().unwrap() {
        let props = &item["payload"]["properties"];
        assert_eq!(props["__geo"], false);
        assert_eq!(item["type"], "track");
        assert_eq!(
            item["payload"]["profileId"],
            t.saved.id.as_ref().unwrap().as_str()
        );
        assert!(props.as_object().unwrap().keys().all(|k| matches!(
            k.as_str(),
            "schema" | "os" | "version" | "arch" | "duration" | "channel" | "__geo"
        )));
    }
    t.record(Event::RemoteFetched);
    let old = t.session.as_ref().unwrap().queue.clone();
    assert!(t.choose(false) && t.ticket().is_none());
    crate::runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(2), old.closed())
            .await
            .unwrap()
    });
    assert!(old.is_closed());
    assert!(t.choose(true));
    t.finish(ticket, Event::RemotePushed, None);
    t.record(Event::BranchCreated);
    let (_, batch) = read_request(&listener, 401);
    let text = batch.to_string();
    assert!(
        text.contains("branch_created")
            && !text.contains("remote_")
            && !text.contains("first_launch")
    );
    assert!(t.choose(false));
    assert!(listener.accept().is_err());
}

struct Mock<'a>(&'a AtomicUsize, bool);
impl Transport for Mock<'_> {
    async fn send(&self, batch: &[Sample]) -> Outcome {
        assert!(batch.len() <= BATCH);
        self.0.fetch_add(1, Ordering::SeqCst);
        if self.1 {
            Outcome::Retry
        } else {
            Outcome::Done
        }
    }
}

#[tokio::test]
async fn bounded_batches_retry_cap_and_cross_window_revocation() {
    let (root, _) = fixture();
    let dir = root.path().to_owned();
    let expected = State {
        choice: Choice::Enabled,
        ..State::default()
    };
    State::default().replace(&dir, &expected).unwrap();
    for (retry, revoked, count) in [
        (false, false, QUEUE / BATCH),
        (true, false, 3),
        (false, true, 0),
    ] {
        let (tx, rx) = mpsc::channel(QUEUE);
        let sample = Sample {
            event: Event::AiFailed,
            duration: None,
        };
        for _ in 0..QUEUE {
            assert!(tx.try_send(sample).is_ok());
        }
        assert!(tx.try_send(sample).is_err());
        drop(tx);
        if revoked {
            expected.replace(&dir, &State::default()).unwrap();
        }
        let calls = AtomicUsize::default();
        transport::deliver(
            Mock(&calls, retry),
            rx,
            dir.clone(),
            expected.clone(),
            BATCH,
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), count);
    }
}
