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
        if config.status.code() == Some(1) || (config.status.success() && config.stdout.trim_ascii().is_empty()) {
            tab.attach(cmd, origins);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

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
        if std::env::var_os("GIT_CONFIG_COUNT").is_none() {
            let mut plain = git::git_cmd(dir);
            jobs.tab_credentials(&mut plain, dir, origin);
            assert!(plain.get_envs().any(|(k, _)| k == "GITCRAFT_TAB_SOCKET"));
        }
    }

    #[test]
    fn tab_cache_reuses_only_approved_answers_and_forgets_them() {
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
