//! A lightweight advisory check. The byte token is still verified on every save.
use gitcraft_core::files::{content_token, repo_file};
use std::{
    fs, io,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

type Stamp = Option<(SystemTime, u64)>;

#[derive(Default)]
pub struct Watch {
    token: String,
    checked: Option<(Stamp, bool)>,
    pending: Option<mpsc::Receiver<(Stamp, bool)>>,
    next: Option<Instant>,
}

fn inspect(path: &Path, token: &str, previous: Option<(Stamp, bool)>) -> io::Result<(Stamp, bool)> {
    let metadata = match fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok((None, content_token(None) != token));
        }
        _ => return Ok((None, true)),
    };
    let stamp = Some((metadata.modified()?, metadata.len()));
    if let Some((old, changed)) = previous
        && stamp == old
    {
        return Ok((old, changed));
    }
    // Do not load an arbitrarily large replacement into memory.
    use std::io::Read;
    const LIMIT: u64 = 32 * 1024 * 1024;
    if metadata.len() > LIMIT {
        return Ok((stamp, true));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    Ok((stamp, content_token(Some(&bytes)) != token))
}

impl Watch {
    pub fn changed(&mut self, ctx: &egui::Context, repo: &str, file: &str, token: &str) -> bool {
        if self.token != token {
            *self = Self {
                token: token.to_owned(),
                ..Default::default()
            };
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.checked = Some(result);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let now = Instant::now();
        if self.pending.is_none() && self.next.is_none_or(|due| now >= due) {
            let Ok(path) = repo_file(Path::new(repo), file) else {
                return true;
            };
            let (tx, rx) = mpsc::channel();
            let (ctx, previous, token) = (ctx.clone(), self.checked, self.token.clone());
            self.next = Some(now + Duration::from_secs(3));
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let result = inspect(&path, &token, previous).unwrap_or((None, true));
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        if self.pending.is_none()
            && let Some(next) = self.next
        {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        self.checked.is_some_and(|(_, changed)| changed)
    }
}

#[test]
fn detects_replacement_deletion_and_restoration_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("document");
    let token = content_token(Some(b"base"));
    fs::write(&file, b"base").unwrap();
    let initial = inspect(&file, &token, None).unwrap();
    assert!(!initial.1);
    fs::write(&file, b"external").unwrap();
    assert!(inspect(&file, &token, Some(initial)).unwrap().1);
    assert_eq!(fs::read(&file).unwrap(), b"external");
    fs::remove_file(&file).unwrap();
    let missing = inspect(&file, &token, None).unwrap();
    assert!(missing.1);
    fs::write(&file, b"base").unwrap();
    assert!(!inspect(&file, &token, Some(missing)).unwrap().1);
}
