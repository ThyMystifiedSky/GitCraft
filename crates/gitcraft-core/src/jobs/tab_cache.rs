//! Only Git sees credentials. Its cache daemon gets its own process tree because
//! closing a network job kills that job's descendants, even on success.
use super::Jobs;
use crate::{git, process_tree::ProcessTree};
use std::{io::Read, path::Path, process::{Child, Command, Stdio}, sync::{Arc, Mutex, mpsc}, time::Duration};

#[derive(Default)]
pub(super) struct TabCache(Mutex<Option<Daemon>>);

struct Daemon {
    child: Child,
    tree: ProcessTree,
    socket: String,
    _private: tempfile::TempDir,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.tree.kill();
        let _ = self.child.wait();
    }
}

impl Daemon {
    fn start() -> Option<Self> {
        // Git for Windows must create the socket's immediate parent itself.
        let private = tempfile::Builder::new().prefix("gc-").tempdir().ok()?;
        let path = private.path().join("git").join("s");
        let socket = path.to_str()?.to_owned();
        #[cfg(windows)]
        let socket = socket.replace('\\', "/");
        if !path.is_absolute() || socket.len() >= 104 { return None; }
        let mut cmd = git::git_cmd(private.path());
        cmd.args(["credential-cache--daemon", &socket])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let (child, tree) = ProcessTree::spawn(&mut cmd).ok()?;
        let mut daemon = Self { child, tree, socket, _private: private };
        let mut output = daemon.child.stdout.take()?;
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            let mut ready = [0; 3];
            let _ = send.send(output.read_exact(&mut ready).is_ok() && ready == *b"ok\n");
        });
        recv.recv_timeout(Duration::from_secs(2)).ok()?.then_some(daemon)
    }
}

impl TabCache {
    fn attach(&self, cmd: &mut Command, origin: &str) {
        let mut cache = self.0.lock().unwrap();
        if !cache.as_mut().is_some_and(|d| matches!(d.child.try_wait(), Ok(None))) {
            *cache = Daemon::start();
        }
        let Some(daemon) = cache.as_ref() else { return };
        // Quote the environment expansion, never interpolate a path into shell code.
        cmd.env("GITCRAFT_TAB_SOCKET", &daemon.socket)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", format!("credential.{origin}.helper"))
            .env("GIT_CONFIG_VALUE_0", r#"cache --timeout=3600 --socket="$GITCRAFT_TAB_SOCKET""#);
    }
}

// A helper scoped to a user or path may not match an origin-only query.
// Avoid putting remote userinfo or paths on a command line. Defer to Git
// whenever a more specific helper exists anywhere on this origin.
fn scoped_helper(dir: &Path, origin: &str) -> bool {
    let Ok(keys) = git::git_cmd(dir).args(["config", "--null", "--name-only", "--get-regexp", r"^credential\..+\.helper$"]).output() else { return true };
    if !keys.status.success() { return keys.status.code() != Some(1); }
    keys.stdout.split(|byte| *byte == 0).filter(|k| !k.is_empty()).any(|key| {
        let scope = std::str::from_utf8(key).ok()
            .and_then(|k| k.strip_prefix("credential.")).and_then(|k| k.strip_suffix(".helper"));
        let Some(scope) = scope else { return true };
        scope.contains('*') || url::Url::parse(scope).map_or(true, |url| url.origin().ascii_serialization() == origin)
    })
}

impl Jobs {
    // GitCraft keeps one repository tab per folder, including restored tabs.
    pub fn open_tab(&self, dir: &Path) {
        self.tabs.lock().unwrap().insert(dir.to_owned(), Arc::default());
    }

    pub fn close_tab(&self, dir: &Path) {
        let removed = self.tabs.lock().unwrap().remove(dir);
        drop(removed);
    }

    pub fn forget_tab_credentials(&self) {
        let old: Vec<_> = self.tabs.lock().unwrap().values_mut().map(std::mem::take).collect();
        drop(old);
    }

    pub(super) fn tab_credentials(&self, cmd: &mut Command, dir: &Path, origins: &str) {
        // Leave configured accounts, inherited Git config and ambiguous destinations alone.
        if !origins.starts_with("https://") || origins.contains(' ') || std::env::var_os("GIT_CONFIG_COUNT").is_some()
            || cmd.get_envs().any(|(key, _)| key == "GIT_CONFIG_COUNT") { return; }
        let Some(tab) = self.tabs.lock().unwrap().get(dir).cloned() else { return };
        let Ok(config) = git::git_cmd(dir).args(["config", "--get-urlmatch", "credential.helper", origins]).output() else { return };
        let missing = config.status.code() == Some(1) || (config.status.success() && config.stdout.trim_ascii().is_empty());
        if missing && !scoped_helper(dir, origins) { tab.attach(cmd, origins); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    // Exercise Git independently of the application startup path. Builds
    // without Unix sockets and machines with long temp paths can lack a cache.
    fn cache_available() -> bool {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("probe/s");
        let socket = socket.to_str().unwrap().replace('\\', "/");
        if socket.len() >= 104 { return false; }
        let mut child = git::git_cmd(dir.path()).args(["credential-cache", "--socket", &socket, "--timeout", "10", "store"])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let _ = writeln!(child.stdin.take().unwrap(), "protocol=https\nhost=fixture.invalid\nusername=test\npassword=fixture\n");
        let available = child.wait().unwrap().success() && Path::new(&socket).exists();
        let _ = git::git_cmd(dir.path()).args(["credential-cache", "--socket", &socket, "exit"]).output();
        available
    }

    #[test]
    fn tab_cache_defers_to_user_and_path_specific_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert!(git::git_cmd(dir).args(["init", "-q"]).status().unwrap().success());
        for key in ["credential.https://fixture.invalid/team.helper", "credential.https://test@fixture.invalid.helper"] {
            assert!(git::git_cmd(dir).args(["config", key, "fixture"]).status().unwrap().success());
            assert!(scoped_helper(dir, "https://fixture.invalid"));
            assert!(git::git_cmd(dir).args(["config", "--unset", key]).status().unwrap().success());
        }
    }

    #[test]
    fn tab_cache_respects_existing_helpers_and_account_config() {
        let jobs = Jobs::default();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let origin = "https://fixture.invalid";
        jobs.open_tab(dir);
        assert!(git::git_cmd(dir).args(["init", "-q"]).status().unwrap().success());
        assert!(git::git_cmd(dir).args(["config", "credential.helper", "fixture"]).status().unwrap().success());
        let mut cmd = git::git_cmd(dir);
        jobs.tab_credentials(&mut cmd, dir, origin);
        assert!(!cmd.get_envs().any(|(k, _)| k == "GITCRAFT_TAB_SOCKET"));
        assert!(git::git_cmd(dir).args(["config", "credential.helper", ""]).status().unwrap().success());
        cmd.env("GIT_CONFIG_COUNT", "2");
        jobs.tab_credentials(&mut cmd, dir, origin);
        assert!(!cmd.get_envs().any(|(k, _)| k == "GITCRAFT_TAB_SOCKET"));
        if std::env::var_os("GIT_CONFIG_COUNT").is_none() && cache_available() {
            let mut plain = git::git_cmd(dir);
            jobs.tab_credentials(&mut plain, dir, origin);
            assert!(plain.get_envs().any(|(k, _)| k == "GITCRAFT_TAB_SOCKET"));
        }
    }

    #[test]
    fn tab_cache_reuses_only_approved_answers_and_forgets_them() {
        if !cache_available() { eprintln!("Git credential-cache unavailable"); return; }
        let jobs = Jobs::default();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let origin = "https://fixture.invalid";
        let run = |dir: &Path, action: &str| {
            let tab = jobs.tabs.lock().unwrap().get(dir).unwrap().clone();
            let mut cmd = git::git_cmd(dir);
            tab.attach(&mut cmd, origin);
            cmd.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", dir.join("empty"))
                .env("GIT_ASKPASS", "false").args(["credential", action]);
            let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            let extra = if action == "approve" { "username=test\npassword=fixture\n" } else { "" };
            writeln!(child.stdin.take().unwrap(), "url={origin}\n{extra}").unwrap();
            let out = child.wait_with_output().unwrap();
            if action == "fill" { return out.status.success() && out.stdout.windows(16).any(|w| w == b"password=fixture"); }
            assert!(out.status.success(), "{:?}", out.stderr);
            true
        };
        let (a,b) = (a.path(), b.path());
        jobs.open_tab(a);
        jobs.open_tab(b);
        assert!(!run(a, "fill"));
        run(a, "approve");
        assert!(run(a, "fill"));
        assert!(!run(b, "fill"));
        run(a, "reject");
        assert!(!run(a, "fill"));
        run(a, "approve");
        jobs.forget_tab_credentials();
        assert!(!run(a, "fill"));
        run(a, "approve");
        let socket = jobs.tabs.lock().unwrap()[a].0.lock().unwrap().as_ref().unwrap().socket.clone();
        jobs.close_tab(a);
        assert!(!Path::new(&socket).exists());
        jobs.open_tab(a);
        assert!(!run(a, "fill"));
    }
}
