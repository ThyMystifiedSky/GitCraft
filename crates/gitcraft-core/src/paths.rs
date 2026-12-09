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
    legacy: Option<PathBuf>,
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
                // Only explicit absolute roots identify a user's old profile. A shared temporary
                // fallback or a working-directory-relative path is not an automatic import source.
                legacy: env("LOCALAPPDATA").or_else(|| env("HOME")).map(PathBuf::from)
                    .filter(|base| base.is_absolute()).map(|base| base.join("GitCraft")),
                runtime: absolute("XDG_RUNTIME_DIR"),
            }
        }

        pub(super) fn migrate(&self) -> io::Result<()> {
            self.migrate_owned(rustix::process::geteuid().as_raw())
        }

        fn migrate_owned(&self, owner: u32) -> io::Result<()> {
            self.migrate_into(&self.config, ".legacy-settings-migrated", |legacy| {
                let primary = self.config.join("settings.json");
                let backup = self.config.join("settings.json.bak");
                let selected = self.config.join(".legacy-settings-selected");
                // A backup alone belongs to the new profile too. A selection record lets an
                // interrupted import finish its pair, even if it published the primary already.
                if !exists(&selected)? && (exists(&primary)? || exists(&backup)?) { return Ok(()); }
                let Some(legacy) = import_source(&selected, legacy, owner)? else { return Ok(()) };
                if fs::canonicalize(legacy).ok().is_some_and(|old| fs::canonicalize(&self.config).is_ok_and(|new| old == new)) {
                    return Ok(());
                }
                // Coordinate with an older release if it already has a settings lock. Do not
                // create files in the legacy directory, which may be read-only.
                let _old_lock = match source_file(&legacy.join("settings.json.lock"), owner)? {
                    Some(file) => { file.lock_shared()?; Some(file) }
                    None => None,
                };
                let _lock = lock(&self.config.join("settings.json.lock"))?;
                // Recheck under the same lock used by preference writers.
                if exists(&selected)? || (!exists(&primary)? && !exists(&backup)?) {
                    if exists(&legacy.join("settings.json"))? || exists(&legacy.join("settings.json.bak"))? {
                        select_source(&selected, legacy)?;
                    }
                    copy_missing(&legacy.join("settings.json"), &primary, owner)?;
                    copy_missing(&legacy.join("settings.json.bak"), &backup, owner)?;
                }
                Ok(())
            })?;
            self.migrate_into(&self.state, ".legacy-state-migrated", |legacy| {
                let selected = self.state.join(".legacy-state-selected");
                let legacy = import_source(&selected, legacy, owner)?;
                let window = self.state.join("window.json");
                // An older native name already in the destination takes precedence too.
                copy_missing(&self.state.join("egui-window.json"), &window, owner)?;
                let Some(legacy) = legacy else { return Ok(()) };
                select_source(&selected, legacy)?;
                copy_missing(&legacy.join("window.json"), &window, owner)?;
                copy_missing(&legacy.join("egui-window.json"), &window, owner)?;
                for name in ["diagnostics.log", "diagnostics.previous.log"] {
                    copy_missing(&legacy.join(name), &self.state.join(name), owner)?;
                }
                let undo = legacy.join("undo");
                if source_directory(&undo, owner)? {
                    for entry in fs::read_dir(&undo)? {
                        let entry = entry?;
                        let name = entry.file_name();
                        let text = name.to_string_lossy();
                        if text.starts_with("gitcraft-undo-") && text.ends_with(".json") {
                            copy_missing(&entry.path(), &self.state.join("undo").join(name), owner)?;
                        }
                    }
                }
                Ok(())
            })
        }

        fn migrate_into(&self, directory: &Path, marker: &str, import: impl FnOnce(Option<&Path>) -> io::Result<()>) -> io::Result<()> {
            let marker = directory.join(marker);
            if exists(&marker)? { return Ok(()); }
            private_directory(directory)?;
            let _lock = lock(&directory.join(".migration.lock"))?;
            if exists(&marker)? { return Ok(()); }
            import(self.legacy.as_deref())?;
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

    #[derive(serde::Serialize, serde::Deserialize, PartialEq)]
    struct ImportSource {
        version: u32,
        // Native bytes preserve non-UTF-8 Linux paths. Canonicalization permits aliases of
        // the same source; device/inode detect a replacement directory at the same path.
        path: Vec<u8>,
        device: u64,
        inode: u64,
    }

    impl ImportSource {
        fn at(source: &Path) -> io::Result<Self> {
            let path = fs::canonicalize(source)?;
            let metadata = fs::metadata(&path)?;
            Ok(Self { version: 1, path: path.as_os_str().as_encoded_bytes().to_vec(), device: metadata.dev(), inode: metadata.ino() })
        }

        fn verify(&self, record: &Path) -> io::Result<()> {
            let saved = fs::read(record)?;
            if serde_json::from_slice::<Self>(&saved).ok().as_ref() != Some(self) {
                return Err(io::Error::new(io::ErrorKind::InvalidData,
                    format!("cannot resume migration with a different or unverified source; see {}", record.display())));
            }
            Ok(())
        }
    }

    fn import_source<'a>(record: &Path, source: Option<&'a Path>, owner: u32) -> io::Result<Option<&'a Path>> {
        let pending = exists(record)?;
        if let Some(source) = source {
            if source_directory(source, owner)? {
                if pending { ImportSource::at(source)?.verify(record)?; }
                return Ok(Some(source));
            }
        }
        if pending {
            return Err(io::Error::new(io::ErrorKind::NotFound,
                format!("the source of the interrupted migration is unavailable; see {}", record.display())));
        }
        Ok(None)
    }

    fn select_source(record: &Path, source: &Path) -> io::Result<()> {
        let source = ImportSource::at(source)?;
        if !exists(record)? {
            let mut pending = tempfile::NamedTempFile::new_in(record.parent().expect("file has a parent"))?;
            pending.write_all(&serde_json::to_vec(&source).map_err(io::Error::other)?)?;
            publish(pending, record)?;
        }
        source.verify(record)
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

    fn check_source_owner(path: &Path, metadata: &fs::Metadata, owner: u32) -> io::Result<()> {
        if metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied,
                format!("migration source must be owned by the current user and not writable by other users: {}", path.display())));
        }
        Ok(())
    }

    fn source_directory(path: &Path, owner: u32) -> io::Result<bool> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => {
                check_source_owner(path, &metadata, owner)?;
                Ok(true)
            }
            Ok(_) => Err(io::Error::from(io::ErrorKind::NotADirectory)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn source_file(source: &Path, owner: u32) -> io::Result<Option<File>> {
        match fs::metadata(source) {
            Ok(metadata) if metadata.is_file() => {},
            Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a regular file: {}", source.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let file = File::open(source)?;
        let metadata = file.metadata()?;
        check_source_owner(source, &metadata, owner)?;
        if !metadata.is_file() { return Err(io::Error::from(io::ErrorKind::InvalidInput)); }
        Ok(Some(file))
    }

    fn copy_missing(source: &Path, destination: &Path, owner: u32) -> io::Result<()> {
        if exists(destination)? { return Ok(()); }
        let Some(mut source) = source_file(source, owner)? else { return Ok(()) };
        let parent = destination.parent().expect("file has a parent");
        private_directory(parent)?;
        let mut pending = tempfile::NamedTempFile::new_in(parent)?;
        io::copy(&mut source, &mut pending)?;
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

        impl Directories {
            fn legacy(&self) -> &Path { self.legacy.as_deref().expect("fixture has a legacy root") }
        }

        fn dirs(home: &Path) -> Directories { Directories::linux(home, |name| (name == "HOME").then(|| home.as_os_str().to_owned())) }
        fn put(path: &Path, body: &[u8]) {
            private_directory(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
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
                assert_eq!(d.legacy(), home.join("GitCraft"));
                assert!(d.runtime.is_none());
            }
            let d = Directories::linux(home, |name| Some(OsString::from(format!("/custom/{name}"))));
            assert_eq!(d.config, Path::new("/custom/XDG_CONFIG_HOME/gitcraft"));
            assert_eq!(d.state, Path::new("/custom/XDG_STATE_HOME/gitcraft"));
            assert_eq!(d.data, Path::new("/custom/XDG_DATA_HOME/gitcraft"));
            assert_eq!(d.runtime.as_deref(), Some(Path::new("/custom/XDG_RUNTIME_DIR")));
            assert_eq!(d.legacy(), Path::new("/custom/LOCALAPPDATA/GitCraft"));
        }

        #[test]
        fn ambiguous_legacy_roots_are_not_automatically_imported() {
            let home = Path::new("/home/example");
            for value in [None, Some(OsString::from("")), Some(OsString::from("relative"))] {
                let d = Directories::linux(home, |name| (name == "HOME").then(|| value.clone()).flatten());
                assert!(d.legacy.is_none());
            }
            // An invalid LOCALAPPDATA was the old build's source; do not silently select HOME instead.
            let d = Directories::linux(home, |name| match name {
                "HOME" => Some(home.as_os_str().to_owned()),
                "LOCALAPPDATA" => Some("relative".into()),
                _ => None,
            });
            assert!(d.legacy.is_none());
        }

        #[test]
        fn foreign_owned_sources_are_refused_before_import() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            let file = d.legacy().join("settings.json");
            put(&file, b"{\"settings\":{}}");
            // Inject a different expected UID, without requiring chown privileges in the fixture.
            let other = rustix::process::geteuid().as_raw().wrapping_add(1);
            assert_eq!(d.migrate_owned(other).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(!d.config.join("settings.json").exists());
            assert!(!d.config.join(".legacy-settings-migrated").exists());
            assert_eq!(source_file(&file, other).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(fs::read(&file).unwrap(), b"{\"settings\":{}}");
        }

        #[test]
        fn sources_writable_by_other_users_are_refused_and_can_be_retried() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            let file = d.legacy().join("settings.json");
            put(&file, b"{\"settings\":{}}");
            fs::set_permissions(d.legacy(), fs::Permissions::from_mode(0o777)).unwrap();
            assert_eq!(d.migrate().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            fs::set_permissions(d.legacy(), fs::Permissions::from_mode(0o700)).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o662)).unwrap();
            assert_eq!(d.migrate().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(!d.config.join("settings.json").exists());
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
            put(&d.legacy().join("undo/gitcraft-undo-abc.json"), b"history");
            fs::set_permissions(d.legacy().join("undo"), fs::Permissions::from_mode(0o770)).unwrap();
            assert_eq!(d.migrate().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(!d.state.join(".legacy-state-migrated").exists());
            fs::set_permissions(d.legacy().join("undo"), fs::Permissions::from_mode(0o700)).unwrap();
            d.migrate().unwrap();
            assert_eq!(fs::read(d.config.join("settings.json")).unwrap(), b"{\"settings\":{}}");
            assert_eq!(fs::read(d.state.join("undo/gitcraft-undo-abc.json")).unwrap(), b"history");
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
            ] { put(&d.legacy().join(name), body); }
            d.migrate().unwrap();
            assert_eq!(fs::read(d.config.join("settings.json")).unwrap(), settings);
            let loaded = crate::settings_file::load(&d.config.join("settings.json")).unwrap();
            assert_eq!(loaded["future"]["keep"], true);
            assert_eq!(loaded["drafts"]["/repo"], "work");
            for name in ["window.json", "diagnostics.log", "diagnostics.previous.log", "undo/gitcraft-undo-abc.json"] {
                assert_eq!(fs::read(d.state.join(name)).unwrap(), fs::read(d.legacy().join(name)).unwrap());
            }
            assert_eq!(fs::read(d.legacy().join("settings.json")).unwrap(), settings);
            assert_eq!(fs::read(d.legacy().join("sample-project/file")).unwrap(), b"working copy");
            assert!(!d.data.exists());
            assert!(!d.state.join("agent-status").exists());
            assert!(!d.legacy().join("settings.json.lock").exists());
            assert_eq!(fs::metadata(&d.config).unwrap().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(d.config.join("settings.json")).unwrap().mode() & 0o777, 0o600);
        }

        #[test]
        fn existing_xdg_files_and_a_backup_only_profile_take_precedence() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"{\"settings\":{\"zoom\":1}}");
            put(&d.legacy().join("settings.json.bak"), b"{\"settings\":{\"zoom\":0.5}}");
            put(&d.config.join("settings.json.bak"), b"{\"settings\":{\"zoom\":2}}");
            put(&d.legacy().join("window.json"), b"legacy window");
            put(&d.state.join("window.json"), b"new window");
            put(&d.legacy().join("undo/gitcraft-undo-abc.json"), b"legacy undo");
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
            put(&d.legacy().join("settings.json"), b"damaged");
            put(&d.legacy().join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            d.migrate().unwrap();
            let loaded = crate::settings_file::load(&d.config.join("settings.json")).unwrap();
            assert_eq!(loaded["settings"]["zoom"], 1.5);
            assert!(loaded.get("recoveryWarning").is_some());
            assert_eq!(fs::read(d.legacy().join("settings.json")).unwrap(), b"damaged");
        }

        #[test]
        fn interrupted_settings_import_refuses_a_different_source() {
            let home = tempfile::tempdir().unwrap();
            let mut d = dirs(home.path());
            let original = d.legacy().to_path_buf();
            put(&original.join("settings.json"), b"damaged source A");
            let backup = original.join("settings.json.bak");
            private_directory(&backup).unwrap();
            assert!(d.migrate().is_err());
            assert!(d.config.join(".legacy-settings-selected").is_file());
            let other = home.path().join("other/GitCraft");
            put(&other.join("settings.json"), b"{\"profile\":\"B\"}");
            put(&other.join("settings.json.bak"), b"{\"profile\":\"B backup\"}");
            d.legacy = Some(other);
            assert!(d.migrate().is_err(), "a partial pair must not take its backup from another profile");
            assert_eq!(fs::read(d.config.join("settings.json")).unwrap(), b"damaged source A");
            assert!(!d.config.join("settings.json.bak").exists());
            assert!(!d.config.join(".legacy-settings-migrated").exists());
            d.legacy = Some(original);
            fs::remove_dir(&backup).unwrap();
            put(&backup, b"{\"profile\":\"A backup\"}");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["profile"], "A backup");
        }

        #[test]
        fn interrupted_import_cannot_complete_without_its_source() {
            for unset in [true, false] {
                let home = tempfile::tempdir().unwrap();
                let mut d = dirs(home.path());
                let original = d.legacy().to_path_buf();
                put(&original.join("settings.json"), b"{}");
                private_directory(&original.join("settings.json.bak")).unwrap();
                assert!(d.migrate().is_err());
                if unset { d.legacy = None; }
                else { fs::rename(&original, home.path().join("moved-source")).unwrap(); }
                assert!(d.migrate().is_err(), "an unavailable source must leave the import pending");
                assert!(!d.config.join(".legacy-settings-migrated").exists());
                assert!(!d.config.join("settings.json.bak").exists());
            }
        }

        #[test]
        fn interrupted_state_import_refuses_a_different_source() {
            let home = tempfile::tempdir().unwrap();
            let mut d = dirs(home.path());
            put(&d.legacy().join("window.json"), b"window A");
            private_directory(&d.legacy().join("undo/gitcraft-undo-bad.json")).unwrap();
            assert!(d.migrate().is_err());
            let other = home.path().join("other/GitCraft");
            put(&other.join("undo/gitcraft-undo-new.json"), b"history B");
            d.legacy = Some(other);
            assert!(d.migrate().is_err());
            assert_eq!(fs::read(d.state.join("window.json")).unwrap(), b"window A");
            assert!(!d.state.join("undo/gitcraft-undo-new.json").exists());
            assert!(!d.state.join(".legacy-state-migrated").exists());
        }

        #[test]
        fn interrupted_settings_pair_still_imports_its_recovery_backup() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"damaged");
            put(&d.legacy().join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            // Simulate interruption after publishing the primary but before its backup.
            private_directory(&d.config).unwrap();
            select_source(&d.config.join(".legacy-settings-selected"), d.legacy()).unwrap();
            put(&d.config.join("settings.json"), b"damaged");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
        }

        #[test]
        fn interrupted_import_rejects_a_replacement_directory_at_the_same_path() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"source A");
            private_directory(&d.legacy().join("settings.json.bak")).unwrap();
            assert!(d.migrate().is_err());
            fs::rename(d.legacy(), home.path().join("original-source")).unwrap();
            put(&d.legacy().join("settings.json.bak"), b"{\"profile\":\"B backup\"}");
            assert!(d.migrate().is_err());
            assert!(!d.config.join("settings.json.bak").exists());
            assert!(!d.config.join(".legacy-settings-migrated").exists());
        }

        #[test]
        fn source_aliases_resume_and_unverified_selection_records_require_recovery() {
            let home = tempfile::tempdir().unwrap();
            let mut d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"{}");
            private_directory(&d.legacy().join("settings.json.bak")).unwrap();
            assert!(d.migrate().is_err());
            fs::remove_dir(d.legacy().join("settings.json.bak")).unwrap();
            put(&d.legacy().join("settings.json.bak"), b"{\"profile\":\"A\"}");
            let alias = home.path().join("source-alias");
            std::os::unix::fs::symlink(d.legacy(), &alias).unwrap();
            d.legacy = Some(alias);
            d.migrate().unwrap();
            assert_eq!(fs::read(d.config.join("settings.json.bak")).unwrap(), b"{\"profile\":\"A\"}");

            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json.bak"), b"{\"profile\":\"unverified\"}");
            put(&d.config.join("settings.json"), b"partial unknown source");
            put(&d.config.join(".legacy-settings-selected"), b"1\n");
            assert!(d.migrate().is_err());
            assert!(!d.config.join("settings.json.bak").exists());
        }

        #[test]
        fn a_symlink_to_the_legacy_config_does_not_lock_the_same_file_twice() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            private_directory(d.legacy()).unwrap();
            put(&d.legacy().join("settings.json.lock"), b"");
            fs::create_dir_all(d.config.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(d.legacy(), &d.config).unwrap();
            d.migrate().unwrap();
            assert!(d.config.join(".legacy-settings-migrated").exists());
        }

        #[test]
        fn missing_primary_and_old_window_name_are_recovered() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json.bak"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy().join("egui-window.json"), b"old native placement");
            d.migrate().unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
            assert_eq!(fs::read(d.state.join("window.json")).unwrap(), b"old native placement");
            assert!(d.legacy().join("egui-window.json").exists());
        }

        #[test]
        fn failed_import_is_retryable_without_overwriting_completed_files() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"{\"settings\":{}}");
            put(&d.legacy().join("window.json"), b"window");
            let bad = d.legacy().join("undo/gitcraft-undo-bad.json");
            private_directory(&bad).unwrap();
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
            put(&d.legacy().join("settings.json"), b"{}");
            put(&d.legacy().join("window.json"), b"window");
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
            assert!(!d.legacy().exists());
        }

        #[test]
        fn migration_shares_the_read_only_legacy_lock_with_other_readers() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy().join("settings.json.lock"), b"");
            let reader = File::open(d.legacy().join("settings.json.lock")).unwrap();
            reader.lock_shared().unwrap();
            let (sent, received) = std::sync::mpsc::channel();
            let worker = std::thread::spawn(move || sent.send(d.migrate()).unwrap());
            let result = received.recv_timeout(std::time::Duration::from_secs(3));
            // Release before asserting so a regression cannot leave a blocked thread behind.
            reader.unlock().unwrap();
            worker.join().unwrap();
            result.expect("migration should coexist with a legacy reader").unwrap();
            assert!(dirs(home.path()).config.join("settings.json").is_file());
        }

        #[test]
        fn migration_waits_for_the_legacy_writer_before_reading_the_pair() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            let primary = d.legacy().join("settings.json");
            let backup = d.legacy().join("settings.json.bak");
            put(&primary, b"{\"settings\":{\"zoom\":1}}");
            let writer = lock(&d.legacy().join("settings.json.lock")).unwrap();
            let (ready, started) = std::sync::mpsc::channel();
            let (sent, received) = std::sync::mpsc::channel();
            let worker = std::thread::spawn(move || {
                ready.send(()).unwrap();
                sent.send(d.migrate()).unwrap();
            });
            started.recv().unwrap();
            let early = received.recv_timeout(std::time::Duration::from_millis(150));
            put(&backup, b"{\"settings\":{\"zoom\":1}}");
            put(&primary, b"{\"settings\":{\"zoom\":2}}");
            writer.unlock().unwrap();
            worker.join().unwrap();
            assert!(matches!(early, Err(std::sync::mpsc::RecvTimeoutError::Timeout)));
            received.recv().unwrap().unwrap();
            let d = dirs(home.path());
            assert_eq!(fs::read(d.config.join("settings.json")).unwrap(), fs::read(primary).unwrap());
            assert_eq!(fs::read(d.config.join("settings.json.bak")).unwrap(), fs::read(backup).unwrap());
        }

        #[test]
        fn imports_a_read_only_legacy_profile_and_preserves_its_permissions() {
            let home = tempfile::tempdir().unwrap();
            let d = dirs(home.path());
            put(&d.legacy().join("settings.json"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy().join("settings.json.lock"), b"");
            fs::set_permissions(d.legacy().join("settings.json"), fs::Permissions::from_mode(0o400)).unwrap();
            fs::set_permissions(d.legacy().join("settings.json.lock"), fs::Permissions::from_mode(0o400)).unwrap();
            fs::set_permissions(d.legacy(), fs::Permissions::from_mode(0o500)).unwrap();
            let result = d.migrate();
            assert_eq!(fs::metadata(d.legacy()).unwrap().mode() & 0o777, 0o500);
            // Restore access so the fixture's owner can clean it up.
            fs::set_permissions(d.legacy(), fs::Permissions::from_mode(0o700)).unwrap();
            result.unwrap();
            assert_eq!(crate::settings_file::load(&d.config.join("settings.json")).unwrap()["settings"]["zoom"], 1.5);
            assert_eq!(fs::metadata(d.legacy().join("settings.json")).unwrap().mode() & 0o777, 0o400);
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
            put(&d.legacy().join("settings.json"), b"{\"settings\":{\"zoom\":1.5}}");
            put(&d.legacy().join("undo/gitcraft-undo-abc.json"), b"history");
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
