//! Local only. No profile sync, ordinary settings export, recovery backup or
//! fall back to an older decision when this file cannot be read.
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::{io, path::Path};

const FILE: &str = "telemetry.json";
const LOCK: &str = "telemetry.lock";
const DISCLOSURE: u8 = 1;

/// Release the advisory lock at the end of the transaction even if a
/// concurrent process launch still holds a duplicate file description.
pub(super) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_duplicate_descriptor_cannot_extend_a_completed_write() {
    let dir = tempfile::tempdir().unwrap();
    let lock = State::lock(dir.path(), LOCK).unwrap();
    let _duplicate = lock.0.try_clone().unwrap();
    assert!(State::lock(dir.path(), LOCK).is_err());
    drop(lock);
    let _next = State::lock(dir.path(), LOCK).unwrap();
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Choice {
    #[default]
    Pending,
    Enabled,
    Disabled,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    pub disclosure: u8,
    pub choice: Choice,
    pub id: Option<String>,
    pub version: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            disclosure: DISCLOSURE,
            choice: Choice::Pending,
            id: None,
            version: None,
        }
    }
}

pub(super) fn random_id() -> Option<String> {
    let mut bytes = [0; 16];
    // Use GitCraft's existing ring provider for OS randomness.
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut bytes)
        .ok()?;
    Some(format!("{:032x}", u128::from_le_bytes(bytes)))
}

impl State {
    pub fn read(dir: &Path) -> Self {
        Self::load(dir).unwrap_or_default()
    }

    fn load(dir: &Path) -> Option<Self> {
        #[cfg(target_os = "linux")]
        let file = crate::storage::Directory::open(dir)
            .ok()?
            .open_file(FILE, false, false)
            .ok()?;
        #[cfg(not(target_os = "linux"))]
        let file = {
            let path = dir.join(FILE);
            if !path.symlink_metadata().ok()?.is_file() {
                return None;
            }
            File::open(path).ok()?
        };
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 1024 {
            return None;
        }
        let value: Self =
            serde_json::from_reader(io::BufReader::new(io::Read::take(file, 1025))).ok()?;
        if value
            .id
            .as_ref()
            .is_some_and(|id| id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return None;
        }
        // New disclosure requires fresh permission. A refusal stays a refusal.
        if value.disclosure != DISCLOSURE && value.choice != Choice::Disabled {
            return None;
        }
        Some(value)
    }

    pub fn lock(dir: &Path, name: &str) -> io::Result<Lock> {
        #[cfg(target_os = "linux")]
        let lock = crate::storage::Directory::create(dir)?.lock_file(name)?;
        #[cfg(not(target_os = "linux"))]
        let lock = {
            std::fs::create_dir_all(dir)?;
            File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join(name))?
        };
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Lock(lock))
    }

    // Reject stale opt-ins and resets. An explicit opt-out always wins.
    pub fn replace(&self, dir: &Path, next: &Self) -> io::Result<Self> {
        let _lock = Self::lock(dir, LOCK)?;
        let current = Self::read(dir);
        let mut next = next.clone();
        if next.choice == Choice::Disabled {
            next.version = current.version;
        } else if current != *self {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let bytes = serde_json::to_vec(&next)?;
        #[cfg(target_os = "linux")]
        {
            crate::storage::Directory::open(dir)?.write(FILE, &bytes, true)?;
        }
        #[cfg(not(target_os = "linux"))]
        crate::settings_file::write_atomic(&dir.join(FILE), &bytes)?;
        Ok(next)
    }
}
