//! One private, atomic snapshot per file. Only the owning editor writes or removes it.
use egui::Ui;
use gitcraft_core::files::{content_token, write_replacing};
use std::{
    fs, io,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Snapshot {
    repo: String,
    file: String,
    token: String,
    text: String,
}

enum Command {
    Save(String, String),
    Clear,
}
enum Event {
    Ready(Option<Snapshot>),
    Saved,
    Error,
}

#[derive(Default)]
pub struct Recovery {
    worker: Option<(mpsc::Sender<Command>, mpsc::Receiver<Event>)>,
    pending: Option<Snapshot>,
    loading: bool,
    writing: bool,
    failed: bool,
    saved: Option<(u64, String)>,
    due: Option<Instant>,
}

fn serve(
    dir: &Path,
    repo: String,
    file: String,
    rx: mpsc::Receiver<Command>,
    report: impl Fn(Event),
) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(dir)?;
    let id = content_token(Some(format!("{repo}\0{file}").as_bytes()));
    let path = dir.join(&id);
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(format!("{id}.lock")))?;
    lock.try_lock().map_err(io::Error::other)?;
    let pending = match fs::read(&path) {
        Ok(data) => {
            let s: Snapshot = serde_json::from_slice(&data)?;
            if s.repo != repo || s.file != file {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Some(s)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    report(Event::Ready(pending));
    for command in rx {
        match command {
            Command::Save(token, text) => {
                let snapshot = Snapshot {
                    repo: repo.clone(),
                    file: file.clone(),
                    token,
                    text,
                };
                write_replacing(&path, &serde_json::to_vec(&snapshot)?)?;
                report(Event::Saved);
            }
            Command::Clear => {
                if let Err(e) = fs::remove_file(&path)
                    && e.kind() != io::ErrorKind::NotFound
                {
                    return Err(e);
                }
                report(Event::Saved);
            }
        }
    }
    Ok(())
}

impl Recovery {
    pub fn clear(&mut self) {
        if let Some((tx, _)) = &self.worker {
            let _ = tx.send(Command::Clear);
        }
        *self = Self::default();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        settings: &crate::settings::Store,
        repo: &str,
        file: &str,
        token: &mut Option<String>,
        draft: &mut Option<String>,
        edits: &mut u64,
        saving: bool,
    ) -> bool {
        if self.worker.is_none() {
            let Some(dir) = settings.recovery_dir() else {
                return false;
            };
            let (tx, rx) = mpsc::channel();
            let (send, events) = mpsc::channel();
            self.worker = Some((tx, events));
            self.loading = true;
            let (ctx, repo, file) = (ui.ctx().clone(), repo.to_owned(), file.to_owned());
            std::thread::spawn(move || {
                let report = |event| {
                    let _ = send.send(event);
                    ctx.request_repaint();
                };
                if serve(&dir, repo, file, rx, &report).is_err() {
                    report(Event::Error);
                }
            });
        }
        let Some((tx, events)) = &self.worker else {
            return false;
        };
        for event in events.try_iter() {
            match event {
                Event::Ready(pending) => {
                    self.pending = pending;
                    self.loading = false;
                }
                Event::Saved => self.writing = false,
                Event::Error => {
                    self.loading = false;
                    self.failed = true;
                }
            }
        }
        if self.failed {
            ui.label(tr!("diff-recovery-unavailable"));
            return false;
        }
        if self.loading {
            ui.label(tr!("diff-recovery-loading"));
            return true;
        }
        if let Some(s) = &self.pending {
            let matches = token.as_ref() == Some(&s.token) && draft.is_none();
            let mut restore = false;
            let mut remove = false;
            ui.horizontal_wrapped(|ui| {
                if matches {
                    ui.label(tr!("diff-recovery-found"));
                    restore = ui.button(tr!("diff-recovery-restore")).clicked();
                } else {
                    ui.label(tr!("diff-recovery-conflict"));
                }
                remove = ui.button(tr!("diff-recovery-remove")).clicked();
            });
            if !matches {
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&s.text).monospace()).selectable(true),
                    );
                });
            }
            if restore {
                *draft = self.pending.take().map(|s| s.text);
                *edits += 1;
            } else if remove {
                self.pending = None;
                let _ = tx.send(Command::Clear);
            }
            return true;
        }
        if !saving
            && !self.writing
            && let (Some(text), Some(token)) = (draft.as_ref(), token.as_ref())
            && self
                .saved
                .as_ref()
                .is_none_or(|(n, t)| n != edits || t != token)
        {
            let due = *self
                .due
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(600));
            if Instant::now() >= due {
                self.due = None;
                self.writing = tx.send(Command::Save(token.clone(), text.clone())).is_ok();
                self.saved = Some((*edits, token.clone()));
            } else {
                ui.ctx()
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_session_recovers_latest_and_explicit_clear_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let run = |repo: &str, commands: Vec<Command>| {
            let (tx, rx) = mpsc::channel();
            for c in commands {
                tx.send(c).unwrap();
            }
            drop(tx);
            let found = std::cell::RefCell::new(None);
            serve(dir.path(), repo.into(), "a".into(), rx, |event| {
                if let Event::Ready(s) = event {
                    found.replace(s);
                }
            })
            .unwrap();
            found.into_inner()
        };
        assert!(
            run(
                "one",
                vec![
                    Command::Save("base".into(), "old".into()),
                    Command::Save("base".into(), "new".into())
                ]
            )
            .is_none()
        );
        assert!(run("two", vec![]).is_none());
        let recovered = run("one", vec![Command::Clear]).unwrap();
        assert_eq!(recovered.text, "new");
        assert_eq!(recovered.token, "base");
        assert!(run("one", vec![]).is_none());
    }
}
