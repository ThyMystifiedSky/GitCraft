//! Application-owned files. Linux follows XDG; other platforms keep their existing layout.
//!
//! Migration copies only known preferences and state, never repositories or live agent events.
//! The old files remain available to earlier releases and for manual recovery.

use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug)]
struct Directories {
    config: PathBuf,
    state: PathBuf,
    data: PathBuf,
    #[cfg(target_os = "linux")]
    legacy: PathBuf,
    #[cfg(target_os = "linux")]
    runtime: Option<PathBuf>,
}

fn directories() -> &'static Directories {
    static DIRS: OnceLock<Directories> = OnceLock::new();
    DIRS.get_or_init(|| {
        #[cfg(target_os = "linux")]
        {
            // home_dir also consults the password database when HOME is not available.
            let home = std::env::home_dir().filter(|path| path.is_absolute()).unwrap_or_else(|| {
                std::env::temp_dir().join(format!("gitcraft-{}", rustix::process::geteuid().as_raw()))
            });
            Directories::linux(&home, |name| std::env::var_os(name))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let root = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("GitCraft");
            Directories { config: root.clone(), state: root.clone(), data: root }
        }
    })
}

pub fn config_dir() -> PathBuf { directories().config.clone() }
pub fn state_dir() -> PathBuf { directories().state.clone() }
pub fn data_dir() -> PathBuf { directories().data.clone() }

pub(crate) fn prepare_data_dir() -> std::io::Result<PathBuf> {
    let path = data_dir();
    #[cfg(target_os = "linux")]
    linux::private_directory(&path)?;
    #[cfg(not(target_os = "linux"))]
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// Called before opening preferences or window state, including for a separate repository window.
pub fn migrate() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    directories().migrate()?;
    Ok(())
}

/// A directory shared by the GUI and independently launched agent hooks.
pub fn runtime_dir() -> std::io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        let uid = rustix::process::geteuid().as_raw();
        let root = ROOT.get_or_init(|| {
            let (root, fallback) = linux::runtime_root(directories().runtime.as_deref(), &std::env::temp_dir(), uid);
            if fallback {
                eprintln!("GitCraft: XDG_RUNTIME_DIR is unavailable or not private; using {}.", root.display());
            }
            root
        });
        // A temporary-directory cleaner may remove the directory while the app is running.
        linux::ensure_runtime(root, uid)?;
        Ok(root.clone())
    }
    #[cfg(not(target_os = "linux"))]
    Ok(data_dir())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Directories;
    use std::ffi::OsString;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::{Path, PathBuf};

    impl Directories {
        pub(super) fn linux(home: &Path, env: impl Fn(&str) -> Option<OsString>) -> Self {
            let absolute = |name| env(name).map(PathBuf::from).filter(|path| path.is_absolute());
            let root = |name, fallback| absolute(name).unwrap_or_else(|| home.join(fallback)).join("gitcraft");
            Self {
                config: root("XDG_CONFIG_HOME", ".config"),
                state: root("XDG_STATE_HOME", ".local/state"),
                data: root("XDG_DATA_HOME", ".local/share"),
                // Read the directory an earlier release actually used, even if LOCALAPPDATA was set.
                legacy: env("LOCALAPPDATA").or_else(|| env("HOME")).map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir).join("GitCraft"),
                runtime: absolute("XDG_RUNTIME_DIR"),
            }
        }

        pub(super) fn migrate(&self) -> io::Result<()> {
            self.migrate_into(&self.config, ".legacy-settings-migrated", || {
                let primary = self.config.join("settings.json");
                let backup = self.config.join("settings.json.bak");
                let selected = self.config.join(".legacy-settings-selected");
                // A backup alone belongs to the new profile too. A selection record lets an
                // interrupted import finish its pair, even if it published the primary already.
                if !exists(&selected)? && (exists(&primary)? || exists(&backup)?) { return Ok(()); }
                if fs::canonicalize(&self.legacy).ok().is_some_and(|old| fs::canonicalize(&self.config).is_ok_and(|new| old == new)) {
                    return Ok(());
                }
                // Coordinate with an older release if it already has a settings lock. Do not
                // create files in the legacy directory, which may be read-only.
                let _old_lock = match File::open(self.legacy.join("settings.json.lock")) {
                    Ok(file) => { file.lock()?; Some(file) }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error),
                };
                let _lock = lock(&self.config.join("settings.json.lock"))?;
                // Recheck under the same lock used by preference writers.
                if exists(&selected)? || (!exists(&primary)? && !exists(&backup)?) {
                    if exists(&self.legacy.join("settings.json"))? || exists(&self.legacy.join("settings.json.bak"))? {
                        mark(&selected)?;
                    }
                    copy_missing(&self.legacy.join("settings.json"), &primary)?;
                    copy_missing(&self.legacy.join("settings.json.bak"), &backup)?;
                }
                Ok(())
            })?;
            self.migrate_into(&self.state, ".legacy-state-migrated", || {
                let window = self.state.join("window.json");
                // An older native name already in the destination takes precedence too.
                copy_missing(&self.state.join("egui-window.json"), &window)?;
                copy_missing(&self.legacy.join("window.json"), &window)?;
                copy_missing(&self.legacy.join("egui-window.json"), &window)?;
                for name in ["diagnostics.log", "diagnostics.previous.log"] {
                    copy_missing(&self.legacy.join(name), &self.state.join(name))?;
                }
                match fs::read_dir(self.legacy.join("undo")) {
                    Ok(entries) => for entry in entries {
                        let entry = entry?;
                        let name = entry.file_name();
                        let text = name.to_string_lossy();
                        if text.starts_with("gitcraft-undo-") && text.ends_with(".json") {
                            copy_missing(&entry.path(), &self.state.join("undo").join(name))?;
                        }
                    },
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {},
                    Err(error) => return Err(error),
                }
                Ok(())
            })
        }

        fn migrate_into(&self, directory: &Path, marker: &str, import: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
            let marker = directory.join(marker);
            if exists(&marker)? { return Ok(()); }
            private_directory(directory)?;
            let _lock = lock(&directory.join(".migration.lock"))?;
            if exists(&marker)? { return Ok(()); }
            import()?;
            mark(&marker)
        }
    }

    fn exists(path: &Path) -> io::Result<bool> {
        match path.symlink_metadata() {
            Ok(_) => Ok(true), // A dangling destination symlink must not be replaced either.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(super) fn private_directory(path: &Path) -> io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
    }

    fn mark(path: &Path) -> io::Result<()> {
        if exists(path)? { return Ok(()); }
        let mut pending = tempfile::NamedTempFile::new_in(path.parent().expect("file has a parent"))?;
        pending.write_all(b"1\n")?;
        publish(pending, path)
    }

    fn lock(path: &Path) -> io::Result<File> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path)?;
        file.lock()?;
        Ok(file)
    }

    /// Publish a complete, flushed file without replacing a destination made by another writer.
    fn publish(file: tempfile::NamedTempFile, destination: &Path) -> io::Result<()> {
        file.as_file().sync_all()?;
        match file.persist_noclobber(destination) {
            Ok(_) => File::open(destination.parent().expect("file has a parent"))?.sync_all(),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error.error),
        }
    }

    fn copy_missing(source: &Path, destination: &Path) -> io::Result<()> {
        if exists(destination)? { return Ok(()); }
        match fs::metadata(source) {
            Ok(metadata) if metadata.is_file() => {},
            Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a regular file: {}", source.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        let parent = destination.parent().expect("file has a parent");
        private_directory(parent)?;
        let mut pending = tempfile::NamedTempFile::new_in(parent)?;
        io::copy(&mut File::open(source)?, &mut pending)?;
        publish(pending, destination)
    }

    fn is_private(path: &Path, uid: u32) -> bool {
        path.symlink_metadata().is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o777 == 0o700)
    }

    pub(super) fn runtime_root(base: Option<&Path>, temporary: &Path, uid: u32) -> (PathBuf, bool) {
        match base.filter(|base| base.is_absolute() && is_private(base, uid)) {
            Some(base) => (base.join("gitcraft"), false),
            None => (temporary.join(format!("gitcraft-runtime-{uid}")), true),
        }
    }

    pub(super) fn ensure_runtime(path: &Path, uid: u32) -> io::Result<()> {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {},
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {},
            Err(error) => return Err(error),
        }
        if !is_private(path, uid) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, tr!("core-system-runtime-directory-not-private", path = path.display())));
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn dirs(home: &Path) -> Directories { Directories::linux(home, |name| (name == "HOME").then(|| home.as_os_str().to_owned())) }
        fn put(path: &Path, body: &[u8]) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }

        #[test]
        fn xdg_defaults_empty_relative_and_custom_roots() {
            let home = Path::new("/home/example");
            for value in [None, Some(OsString::from("")), Some(OsString::from("relative/path"))] {
                let d = Directories::linux(home, |name| match name {
                    "HOME" => Some(home.as_os_str().to_owned()),
                    "LOCALAPPDATA" => None,
                    _ => value.clone(),
                });
                assert_eq!(d.config, home.join(".config/gitcraft"));
                assert_eq!(d.state, home.join(".local/state/gitcraft"));
                assert_eq!(d.data, home.join(".local/share/gitcraft"));
                assert_eq!(d.legacy, home.join("GitCraft"));
                assert!(d.runtime.is_none());
            }
            let d = Directories::linux(home, |name| Some(OsString::from(format!("/custom/{name}"))));
            assert_eq!(d.config, Path::new("/custom/XDG_CONFIG_HOME/gitcraft"));
            assert_eq!(d.state, Path::new("/custom/XDG_STATE_HOME/gitcraft"));
            assert_eq!(d.data, Path::new("/custom/XDG_DATA_HOME/gitcraft"));
            assert_eq!(d.runtime.as_deref(), Some(Path::new("/custom/XDG_RUNTIME_DIR")));
            assert_eq!(d.legacy, Path::new("/custom/LOCALAPPDATA/GitCraft"));
        }

        #[test]
        fn migrates_preferences_and_state_without_touching_legacy_files_or_repositories() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            let settings = br#"{"settings":{"zoom":1.5},"profiles":[{"id":3}],"tabs":["/repo"],"drafts":{"/repo":"work"},"future":{"keep":true}}"#;
            for (name, body) in [
                ("settings.json", settings.as_slice()), ("settings.json.bak", b"{\"settings\":{}}"),
                ("window.json", b"window"), ("diagnostics.log", b"log"), ("diagnostics.previous.log", b"previous"),
                ("undo/gitcraft-undo-abc.json", b"undo"), ("sample-project/file", b"working copy"),
                ("agent-status/session.json", b"stale event"),
            ] { put(&d.legacy.join(name), body); }
            d.migrate().unwrap();
            assert_eq!(fs::read(d.config.join("settings.json")).unwrap(), settings);
            let loaded = crate::settings_file::load(&d.config.join("settings.json")).unwrap();
            assert_eq!(loaded["future"]["keep"], true);
            assert_eq!(loaded["drafts"]["/repo"], "work");
            for name in ["window.json", "diagnostics.log", "diagnostics.previous.log", "undo/gitcraft-undo-abc.json"] {
                assert_eq!(fs::read(d.state.join(name)).unwrap(), fs::read(d.legacy.join(name)).unwrap());
            }
            assert_eq!(fs::read(d.legacy.join("settings.json")).unwrap(), settings);
            assert_eq!(fs::read(d.legacy.join("sample-project/file")).unwrap(), b"working copy");
            assert!(!d.data.exists());
            assert!(!d.state.join("agent-status").exists());
            assert!(!d.legacy.join("settings.json.lock").exists());
            assert_eq!(fs::metadata(&d.config).unwrap().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(d.config.join("settings.json")).unwrap().mode() & 0o777, 0o600);
        }

        #[test]
        fn existing_xdg_files_and_a_backup_only_profile_take_precedence() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"{\"settings\":{\"zoom\":1}}");
            put(&d.legacy.join("settings.json.bak"), b"{\"settings\":{\"zoom\":0.5}}");
            put(&d.config.join("settings.json.bak"), b"{\"settings\":{\"zoom\":2}}");
            put(&d.legacy.join("window.json"), b"legacy window");
            put(&d.state.join("window.json"), b"new window");
            put(&d.legacy.join("undo/gitcraft-undo-abc.json"), b"legacy undo");
            put(&d.state.join("undo/gitcraft-undo-abc.json"), b"new undo");
            d.migrate().unwrap();
            assert!(!d.config.join("settings.json").exists());
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 2);
            assert_eq!(fs::read(d.state.join("window.json")).unwrap(), b"new window");
            assert_eq!(fs::read(d.state.join("undo/gitcraft-undo-abc.json")).unwrap(), b"new undo");
            // Deleting an imported history must not resurrect its legacy copy on the next launch.
            fs::remove_file(d.state.join("undo/gitcraft-undo-abc.json")).unwrap();
            d.migrate().unwrap();
            assert!(!d.state.join("undo/gitcraft-undo-abc.json").exists());
        }

        #[test]
        fn corrupt_primary_recovers_from_imported_backup_and_preserves_the_original() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"damaged");
            put(&d.legacy.join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            d.migrate().unwrap();
            let loaded = crate::settings_file::load(&d.config.join("settings.json")).unwrap();
            assert_eq!(loaded["settings"]["zoom"], 1.5);
            assert!(loaded.get("recoveryWarning").is_some());
            assert_eq!(fs::read(d.legacy.join("settings.json")).unwrap(), b"damaged");
        }

        #[test]
        fn interrupted_settings_pair_still_imports_its_recovery_backup() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"damaged");
            put(&d.legacy.join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            // Simulate interruption after publishing the primary but before its backup.
            put(&d.config.join(".legacy-settings-selected"), b"1\n");
            put(&d.config.join("settings.json"), b"damaged");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
        }

        #[test]
        fn a_symlink_to_the_legacy_config_does_not_lock_the_same_file_twice() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            fs::create_dir_all(&d.legacy).unwrap();
            put(&d.legacy.join("settings.json.lock"), b"");
            fs::create_dir_all(d.config.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&d.legacy, &d.config).unwrap();
            d.migrate().unwrap();
            assert!(d.config.join(".legacy-settings-migrated").exists());
        }

        #[test]
        fn missing_primary_and_old_window_name_are_recovered() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy.join("egui-window.json"), b"old native placement");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
            assert_eq!(fs::read(d.state.join("window.json")).unwrap(), b"old native placement");
            assert!(d.legacy.join("egui-window.json").exists());
        }

        #[test]
        fn failed_import_is_retryable_without_overwriting_completed_files() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"{\"settings\":{}}");
            put(&d.legacy.join("window.json"), b"window");
            let bad = d.legacy.join("undo/gitcraft-undo-bad.json");
            fs::create_dir_all(&bad).unwrap();
            assert!(d.migrate().is_err());
            assert!(!d.state.join(".legacy-state-migrated").exists());
            put(&d.config.join("settings.json"), b"{\"settings\":{\"zoom\":2}}");
            put(&d.state.join("window.json"), b"updated window");
            fs::remove_dir(&bad).unwrap();
            put(&bad, b"recovered history");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 2);
            assert_eq!(fs::read(d.state.join("window.json")).unwrap(), b"updated window");
            assert_eq!(fs::read(d.state.join("undo/gitcraft-undo-bad.json")).unwrap(), b"recovered history");
        }

        #[test]
        fn shared_config_and_state_root_does_not_deadlock_or_skip_state() {
            let home = tempfile::tempdir().unwrap();
            let base = home.path().join("combined");
            let d = Directories::linux(home.path(), |name| match name {
                "HOME" => Some(home.path().as_os_str().to_owned()),
                name if name.starts_with("XDG_") => Some(base.clone().into_os_string()),
                _ => None,
            });
            put(&d.legacy.join("settings.json"), b"{}");
            put(&d.legacy.join("window.json"), b"window");
            d.migrate().unwrap();
            assert!(d.config.join("settings.json").is_file());
            assert!(d.state.join("window.json").is_file());
        }

        #[test]
        fn fresh_profile_never_creates_the_legacy_directory() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            d.migrate().unwrap();
            assert!(d.config.is_dir());
            assert!(d.state.is_dir());
            assert!(!d.legacy.exists());
        }

        #[test]
        fn imports_a_read_only_legacy_profile_and_preserves_its_permissions() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy.join("settings.json.lock"), b"");
            fs::set_permissions(d.legacy.join("settings.json"), fs::Permissions::from_mode(0o400)).unwrap();
            fs::set_permissions(d.legacy.join("settings.json.lock"), fs::Permissions::from_mode(0o400)).unwrap();
            fs::set_permissions(&d.legacy, fs::Permissions::from_mode(0o500)).unwrap();
            let result = d.migrate();
            assert_eq!(fs::metadata(&d.legacy).unwrap().mode() & 0o777, 0o500);
            // Restore access so the fixture's owner can clean it up.
            fs::set_permissions(&d.legacy, fs::Permissions::from_mode(0o700)).unwrap();
            result.unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
            assert_eq!(fs::metadata(d.legacy.join("settings.json")).unwrap().mode() & 0o777, 0o400);
        }

        #[test]
        fn completed_migration_can_reopen_read_only_directories() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            d.migrate().unwrap();
            for root in [&d.config, &d.state] {
                fs::set_permissions(root.join(".migration.lock"), fs::Permissions::from_mode(0o400)).unwrap();
                fs::set_permissions(root, fs::Permissions::from_mode(0o500)).unwrap();
            }
            let result = d.migrate();
            for root in [&d.config, &d.state] { fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap(); }
            result.unwrap();
        }

        #[test]
        fn independent_processes_import_the_same_profile() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy.join("settings.json"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy.join("undo/gitcraft-undo-abc.json"), b"history");
            let mut children: Vec<_> = (0..3).map(|_| std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "paths::linux::tests::migration_child", "--nocapture"])
                .env("GITCRAFT_TEST_MIGRATION_ROOT", home.path()).spawn().unwrap()).collect();
            for child in &mut children { assert!(child.wait().unwrap().success()); }
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
            assert_eq!(fs::read(d.state.join("undo/gitcraft-undo-abc.json")).unwrap(), b"history");
        }

        #[test]
        fn migration_child() {
            if let Some(home) = std::env::var_os("GITCRAFT_TEST_MIGRATION_ROOT") {
                dirs(Path::new(&home)).migrate().unwrap();
            }
        }

        #[test]
        fn runtime_is_private_and_shared_with_independent_hooks() {
            let temporary = tempfile::tempdir().unwrap();
            let base = temporary.path().join("session");
            let uid = rustix::process::geteuid().as_raw();
            ensure_runtime(&base, uid).unwrap();
            let (root, fallback) = runtime_root(Some(&base), temporary.path(), uid);
            assert!(!fallback);
            assert_eq!(root, base.join("gitcraft"));
            ensure_runtime(&root, uid).unwrap();
            ensure_runtime(&root, uid).unwrap();
            assert!(is_private(&root, uid));
            assert_eq!(runtime_root(None, temporary.path(), uid), runtime_root(Some(Path::new("relative")), temporary.path(), uid));
            let (fallback, used) = runtime_root(None, temporary.path(), uid);
            assert!(used);
            ensure_runtime(&fallback, uid).unwrap();
            assert!(is_private(&fallback, uid));
            assert!(runtime_root(Some(&base), temporary.path(), uid.wrapping_add(1)).1);
        }

        #[test]
        fn runtime_rejects_symlinks_and_non_private_directories() {
            let temporary = tempfile::tempdir().unwrap();
            let uid = rustix::process::geteuid().as_raw();
            let public = temporary.path().join("public");
            fs::create_dir(&public).unwrap();
            fs::set_permissions(&public, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(ensure_runtime(&public, uid).is_err());
            assert!(runtime_root(Some(&public), temporary.path(), uid).1);
            let link = temporary.path().join("link");
            std::os::unix::fs::symlink(&public, &link).unwrap();
            assert!(ensure_runtime(&link, uid).is_err());
            assert!(runtime_root(Some(&link), temporary.path(), uid).1);
        }
    }
}
