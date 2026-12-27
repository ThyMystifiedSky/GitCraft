//! The on-disk copy of the dialogs' hosted lists (`hostedCacheOnDisk`): the repository lists the
//! Clone dialog shows and the destination lists of the New Repository and Add Remote dialogs,
//! in one file under the app's state folder. It keeps names, addresses and target labels only —
//! never a token or another credential — and a copy that is missing, damaged or of another
//! format version is ignored and replaced, never an error the person using GitCraft sees.

use super::clone_picker::Choice;
use super::hosted_cache::Ttl;
use super::{App, CloneRepos, InitTargets};
use crate::app::Msg;
use gitcraft_core::hosting::Config;
use gitcraft_core::publishing::Target;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The format of the file. Anything written under another number is ignored and replaced, so an
/// older GitCraft never shows lists it cannot read correctly.
const VERSION: u32 = 1;

/// The whole copy: one entry per service, each holding what that service answered with.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(in crate::app) struct Disk {
    version: u32,
    #[serde(default)]
    services: HashMap<String, ServiceEntries>,
}

impl Default for Disk {
    fn default() -> Self {
        Disk { version: VERSION, services: HashMap::new() }
    }
}

/// A service's kept lists: what the Clone dialog showed, and where New Repository can publish.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct ServiceEntries {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repos: Option<Saved<Vec<StoredRepo>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    targets: Option<Saved<Vec<Target>>>,
}

/// A kept list with the account it was read for and the moment it was read.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Saved<T> {
    /// The service's account identity (a host or user name from the settings, never a token) as
    /// it was when the list was read. Lists read for another account are not shown again.
    account: String,
    /// Seconds since the Unix epoch, so a lifetime can retire the list across runs.
    kept_at: u64,
    list: T,
}

/// One repository choice of the Clone dialog, as it is kept on disk: what a person reads. The
/// searchable form of the name and the checked web address are rebuilt when it is restored.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(in crate::app) struct StoredRepo {
    name: String,
    url: String,
    private: bool,
}

impl StoredRepo {
    /// What the Clone dialog showed for one repository.
    pub(in crate::app) fn of(name: String, url: String, private: bool) -> StoredRepo {
        StoredRepo { name, url, private }
    }
}

impl Disk {
    /// Keep the Clone dialog's repository list for the service, as read for `account`.
    fn keep_repos(&mut self, service: &str, account: &str, kept_at: u64, repos: Vec<StoredRepo>) {
        self.services.entry(service.to_owned()).or_default().repos =
            Some(Saved { account: account.to_owned(), kept_at, list: repos });
    }

    /// Keep the destinations for the service, as read for `account`.
    fn keep_targets(&mut self, service: &str, account: &str, kept_at: u64, targets: Vec<Target>) {
        self.services.entry(service.to_owned()).or_default().targets =
            Some(Saved { account: account.to_owned(), kept_at, list: targets });
    }

    /// Drop the service's lists, so the next read starts the copy for it again.
    fn forget(&mut self, service: &str) {
        self.services.remove(service);
    }

    /// Drop every list: the accounts changed, or the person asked to clear the cache.
    fn forget_all(&mut self) {
        self.services.clear();
    }

    /// The lists that may be shown again: those read for the accounts signed in now, and, with a
    /// lifetime, those it has not retired yet. With "Until GitCraft closes" nothing comes back —
    /// a session's lists end when the session does, so the on-disk copy only helps with a
    /// lifetime or "Until refreshed".
    fn usable(self, ttl: Ttl, account: &impl Fn(&str) -> String) -> Disk {
        let mut disk = self;
        disk.services.retain(|service, entries| {
            let account_now = account(service);
            if entries.repos.as_ref().is_some_and(|saved| retired(ttl, saved, &account_now)) {
                entries.repos = None;
            }
            if entries.targets.as_ref().is_some_and(|saved| retired(ttl, saved, &account_now)) {
                entries.targets = None;
            }
            entries.repos.is_some() || entries.targets.is_some()
        });
        disk
    }
}

/// Whether a kept list must not be shown again: it was read for another account, the whole
/// session it belonged to is over, or its lifetime ended.
fn retired<T>(ttl: Ttl, saved: &Saved<T>, account_now: &str) -> bool {
    if saved.account != account_now {
        return true;
    }
    match ttl {
        Ttl::Session => true,
        Ttl::UntilRefreshed => false,
        Ttl::After(lifetime) => match kept_instant(saved.kept_at) {
            Some(kept_at) => kept_at.elapsed() > lifetime,
            // Older than this run's clock can name: retired.
            None => true,
        },
    }
}

/// When the list was read, as this run's clock says it. A moment in the future (the clock moved
/// back) reads as just now.
fn kept_instant(kept_at: u64) -> Option<Instant> {
    match SystemTime::now().duration_since(UNIX_EPOCH + Duration::from_secs(kept_at)) {
        Ok(age) => Instant::now().checked_sub(age),
        Err(_) => Some(Instant::now()),
    }
}

/// The account a service's lists belong to, from the service's settings alone: hosts and user
/// names, never a token. An empty identity (github.com and gitlab.com, where only the token says
/// who is signed in) keeps the lists keyed by service; an account change clears them instead.
pub(in crate::app) fn account_of(service: &str, config: &Config) -> String {
    let host = |h: &str| h.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_lowercase();
    let user = |u: &str| u.trim().to_lowercase();
    match service {
        "github-enterprise" => host(&config.github_enterprise_host),
        "gitlab-self" => host(&config.gitlab_host),
        "bitbucket" => user(&config.bitbucket_user),
        "bitbucket-server" => format!("{}/{}", host(&config.bitbucket_server_host), user(&config.bitbucket_server_user)),
        "azure" => user(&config.azure_org),
        "azure-server" => host(&config.azure_server_collection),
        "gitea" => format!("{}/{}", host(&config.gitea_host), user(&config.gitea_user)),
        "forgejo" => format!("{}/{}", host(&config.forgejo_host), user(&config.forgejo_user)),
        "codeberg" => user(&config.codeberg_user),
        _ => String::new(),
    }
}

/// Where the lists are kept: `hosted-cache.json` in the app's state folder.
pub(in crate::app) fn path() -> PathBuf {
    gitcraft_core::paths::state_dir().join("hosted-cache.json")
}

/// What the file held. A missing file is an empty copy; a damaged one, or one of another format
/// version, is ignored (`true`) so the next save replaces it.
pub(in crate::app) fn load(path: &Path) -> (Disk, bool) {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Disk>(&bytes) {
            Ok(disk) if disk.version == VERSION => (disk, false),
            _ => (Disk::default(), true),
        },
        Err(_) => (Disk::default(), false),
    }
}

/// Write the lists: first beside the file, then moved over it, so a half-written copy is never
/// left behind for the next start.
pub(in crate::app) fn save(path: &Path, disk: &Disk) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(disk).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pending = path.with_extension("json.pending");
    std::fs::write(&pending, bytes)?;
    std::fs::rename(&pending, path)
}

/// Take the file away (the copy was switched off, or the person asked to clear the cache).
pub(in crate::app) fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

impl App {
    /// Mirror the Clone dialog's repository list for the service into the on-disk copy and save
    /// it away from the window. Nothing is written while the copy is off.
    pub(super) fn keep_hosted_repos(&mut self, service: &str, repos: &[Choice]) {
        if self.hosted_disk.is_none() {
            return;
        }
        let account = account_of(service, &self.hosting_config());
        let stored: Vec<StoredRepo> = repos.iter().map(StoredRepo::from).collect();
        let Some(disk) = &mut self.hosted_disk else { return };
        disk.keep_repos(service, &account, kept_at_now(), stored);
        self.queue_hosted_disk_save();
    }

    /// The same for the destinations of the New Repository and Add Remote dialogs.
    pub(super) fn keep_hosted_targets(&mut self, service: &str, targets: &[Target]) {
        if self.hosted_disk.is_none() {
            return;
        }
        let account = account_of(service, &self.hosting_config());
        let Some(disk) = &mut self.hosted_disk else { return };
        disk.keep_targets(service, &account, kept_at_now(), targets.to_vec());
        self.queue_hosted_disk_save();
    }

    /// The service's lists are out of date (Refresh or a reconnect read it again): drop its
    /// saved copy, so the next read starts it again.
    pub(crate) fn forget_hosted(&mut self, service: &str) {
        let Some(disk) = &mut self.hosted_disk else { return };
        disk.forget(service);
        self.queue_hosted_disk_save();
    }

    /// The accounts changed: every saved list is as out of date as the session ones, which the
    /// caller clears at the same time.
    pub(crate) fn forget_all_hosted(&mut self) {
        if self.hosted_disk.is_none() && self.settings.flag("hostedCacheOnDisk", false) {
            // A profile can enable persistence in the same change that replaces its hosts.
            self.hosted_disk = Some(Disk::default());
        }
        let Some(disk) = &mut self.hosted_disk else { return };
        disk.forget_all();
        self.queue_hosted_disk_save();
    }

    /// Read the on-disk copy and show its lists again where the lifetime allows: at the start,
    /// and when the copy is switched on. A copy already being kept is left as it is, so reads
    /// the windows made since are not replaced with what the file held. Damaged copies are
    /// replaced at once.
    pub(crate) fn load_hosted_disk(&mut self) {
        if self.hosted_disk.is_some() || !self.settings.flag("hostedCacheOnDisk", false) {
            return;
        }
        let (disk, replace) = if self.hosted_disk_writing {
            // The previous copy is still being removed. Start fresh and queue this copy after it.
            (Disk::default(), true)
        } else {
            load(&path())
        };
        let config = self.hosting_config();
        let disk = disk.usable(self.hosted_ttl(), &|service| account_of(service, &config));
        self.hosted_disk = Some(disk);
        self.restore_hosted_disk();
        if replace {
            self.queue_hosted_disk_save();
        }
    }

    /// The copy was switched off: take it away, file and all.
    pub(crate) fn unload_hosted_disk(&mut self) {
        if self.hosted_disk.take().is_some() {
            self.queue_hosted_disk_save();
        }
    }

    /// Put the copy's lists back into the session caches, so the dialogs show them at once. The
    /// copy holds only lists `usable` let through, and each keeps the moment it was first read.
    fn restore_hosted_disk(&mut self) {
        let Some(disk) = self.hosted_disk.clone() else { return };
        for (service, entries) in disk.services {
            if let Some(saved) = entries.repos
                && let Some(kept_at) = kept_instant(saved.kept_at)
            {
                let repos = saved.list.into_iter().map(|repo| Choice::from_stored(repo.name, repo.url, repo.private)).collect();
                self.clone_repos.insert_at(&service, CloneRepos::Ready(repos), kept_at);
            }
            if let Some(saved) = entries.targets
                && let Some(kept_at) = kept_instant(saved.kept_at)
            {
                self.init_targets.insert_at(&service, InitTargets::Ready(saved.list), kept_at);
            }
        }
    }

    /// One save runs at a time; a change while it runs is saved when it is done, so the file
    /// always ends up holding what the windows last wrote, in the order they wrote it.
    fn queue_hosted_disk_save(&mut self) {
        if self.hosted_disk_writing {
            self.hosted_disk_dirty = true;
            return;
        }
        self.hosted_disk_writing = true;
        self.hosted_disk_dirty = false;
        let on = self.hosted_disk.is_some();
        let disk = self.hosted_disk.clone();
        self.spawn(move || {
            let path = path();
            let outcome = if on {
                disk.as_ref().map(|disk| save(&path, disk))
            } else {
                Some(remove(&path))
            };
            if let Some(Err(error)) = outcome {
                eprintln!("GitCraft: the saved hosting lists could not be written: {error}");
            }
            Msg::Apply(Box::new(move |app: &mut App| {
                app.hosted_disk_writing = false;
                if app.hosted_disk_dirty {
                    app.queue_hosted_disk_save();
                }
            }))
        });
    }
}

/// The moment a list answered, as seconds since the Unix epoch.
fn kept_at_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitcraft_core::hosting;

    fn repo(name: &str, url: &str) -> StoredRepo {
        StoredRepo { name: name.into(), url: url.into(), private: false }
    }

    fn target(id: &str) -> Target {
        Target { id: id.into(), label: format!("Team {id}") }
    }

    fn written(path: &Path) -> Disk {
        let mut disk = Disk::default();
        disk.keep_repos("github", "", kept_at_now(), vec![repo("acme/api", "https://github.com/acme/api")]);
        disk.keep_repos("gitea", "git.example.org/alice", kept_at_now(), vec![repo("acme/web", "https://git.example.org/acme/web")]);
        disk.keep_targets("github", "", kept_at_now(), vec![target("acme")]);
        save(path, &disk).unwrap();
        disk
    }

    #[test]
    fn a_round_trip_through_the_file_keeps_every_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosted-cache.json");
        let disk = written(&path);
        let (loaded, damaged) = load(&path);
        assert!(!damaged, "a copy this version wrote can be read again");
        assert_eq!(loaded, disk);
    }

    #[test]
    fn a_damaged_or_foreign_copy_is_ignored_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosted-cache.json");
        for body in ["", "not json at all", r#"{"version":99,"services":{}}"#, r#"{"services":{}}"#, "[1,2,3]"] {
            std::fs::write(&path, body).unwrap();
            let (disk, damaged) = load(&path);
            assert!(damaged && disk.services.is_empty(), "{body} holds nothing usable");
            save(&path, &disk).unwrap();
            let (reread, damaged) = load(&path);
            assert!(!damaged, "the replaced copy reads again");
            assert_eq!(reread, Disk::default());
        }
    }

    #[test]
    fn a_missing_copy_is_empty_and_not_rewritten_for_its_own_sake() {
        let dir = tempfile::tempdir().unwrap();
        let (disk, damaged) = load(&dir.path().join("hosted-cache.json"));
        assert_eq!(disk, Disk::default());
        assert!(!damaged);
    }

    #[test]
    fn lists_of_other_accounts_and_expired_lists_are_not_shown_again() {
        let mut disk = Disk::default();
        let now = kept_at_now();
        disk.keep_repos("gitea", "git.example.org/alice", now, vec![repo("acme/web", "https://git.example.org/acme/web")]);
        disk.keep_repos("forgejo", "git.example.org/bob", now, vec![repo("acme/ops", "https://git.example.org/acme/ops")]);
        disk.keep_repos("github", "", now, vec![repo("acme/api", "https://github.com/acme/api")]);
        disk.keep_targets("gitea", "git.example.org/alice", now, vec![target("acme")]);
        let config = hosting::Config { gitea_host: "https://Git.Example.org".into(), gitea_user: "alice".into(), ..Default::default() };
        let account = |service: &str| account_of(service, &config);
        // The gitea lists belong to alice's account there; the forgejo ones to someone else's.
        let usable = disk.clone().usable(Ttl::UntilRefreshed, &account);
        assert!(usable.services.contains_key("gitea") && usable.services.contains_key("github"));
        assert!(!usable.services.contains_key("forgejo"), "lists read for another account are dropped");
        assert_eq!(usable.services["gitea"].targets.as_ref().unwrap().list, vec![target("acme")]);
        // With a lifetime, an old list retires and a young one stays.
        let mut disk = Disk::default();
        disk.keep_repos("github", "", now - 6 * 60, vec![repo("acme/api", "https://github.com/acme/api")]);
        disk.keep_targets("github", "", now - 60, vec![target("acme")]);
        let usable = disk.clone().usable(Ttl::After(Duration::from_secs(5 * 60)), &account);
        assert!(usable.services["github"].repos.is_none(), "the repository list outlived its lifetime");
        assert!(usable.services["github"].targets.is_some(), "the destinations are still young enough");
        let usable = disk.usable(Ttl::UntilRefreshed, &account);
        assert!(usable.services["github"].repos.is_some(), "until refreshed, lists never age on their own");
    }

    #[test]
    fn with_the_session_lifetime_nothing_comes_back_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosted-cache.json");
        written(&path);
        let (disk, damaged) = load(&path);
        assert!(!damaged);
        let usable = disk.usable(Ttl::Session, &|_| String::new());
        assert!(usable.services.is_empty(), "a session's lists end when the session does");
    }

    #[test]
    fn a_clock_that_moved_back_reads_lists_as_brand_new() {
        let mut disk = Disk::default();
        let future = kept_at_now() + 60 * 60 * 24 * 365;
        disk.keep_repos("github", "", future, vec![repo("acme/api", "https://github.com/acme/api")]);
        let usable = disk.usable(Ttl::After(Duration::from_secs(60)), &|_| String::new());
        assert!(usable.services.contains_key("github"), "a list from after a clock change is not retired as ancient");
    }

    #[test]
    fn switching_the_copy_off_takes_its_file_away() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosted-cache.json");
        written(&path);
        assert!(path.exists());
        remove(&path).unwrap();
        assert!(!path.exists(), "the copy is gone");
        remove(&path).unwrap();
        assert!(!path.exists(), "removing it again is not an error");
        // A pending half-write left beside the file is not the file.
        std::fs::write(path.with_extension("json.pending"), b"{").unwrap();
        remove(&path).unwrap();
        assert!(path.with_extension("json.pending").exists(), "only the copy itself goes");
    }
}
