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
    Clear(mpsc::Sender<bool>),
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
    cleanup_failed: bool,
    disabled: bool,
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
            Command::Clear(reply) => {
                let removed = match fs::remove_file(&path) {
                    Ok(()) => true,
                    Err(e) => e.kind() == io::ErrorKind::NotFound,
                };
                let _ = reply.send(removed);
            }
        }
    }
    Ok(())
}

impl Recovery {
    // Explicit save/discard may close the process immediately. Wait for the worker's
    // acknowledgement, bounded in case the filesystem stalls.
    fn remove(&mut self) -> bool {
        let Some((tx, _)) = &self.worker else {
            return false;
        };
        let (reply, ack) = mpsc::channel();
        let ok = tx.send(Command::Clear(reply)).is_ok()
            && ack.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        self.cleanup_failed = !ok;
        ok
    }

    pub fn clear(&mut self) -> bool {
        // A draft found on disk belongs to the previous session until explicitly restored.
        if self.pending.is_some() || self.loading || self.saved.is_none() {
            *self = Self::default();
            return true;
        }
        if !self.remove() {
            return false;
        }
        *self = Self::default();
        true
    }

    pub fn ready(&self) -> bool {
        self.disabled || (self.worker.is_some() && !self.loading && self.pending.is_none() && !self.failed)
    }

    fn poll(&mut self) {
        let Some((_, events)) = &self.worker else {
            return;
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
    }

    pub fn tick(
        &mut self,
        ctx: &egui::Context,
        token: &Option<String>,
        draft: &Option<String>,
        edits: u64,
    ) {
        self.poll();
        let Some((tx, _)) = &self.worker else { return };
        if self.pending.is_none()
            && !self.loading
            && !self.failed
            && !self.writing
            && let (Some(text), Some(token)) = (draft.as_ref(), token.as_ref())
            && self
                .saved
                .as_ref()
                .is_none_or(|(n, t)| *n != edits || t != token)
        {
            let due = *self
                .due
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(600));
            if Instant::now() >= due {
                self.due = None;
                self.writing = tx.send(Command::Save(token.clone(), text.clone())).is_ok();
                self.saved = Some((edits, token.clone()));
            } else {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }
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
    ) -> bool {
        if self.worker.is_none() {
            let Some(dir) = settings.recovery_dir() else {
                self.disabled = true;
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
        self.poll();
        if self.cleanup_failed {
            ui.label(tr!("diff-recovery-cleanup"));
        }
        if self.failed {
            ui.label(tr!("diff-recovery-unavailable"));
            if ui.button(tr!("diff-recovery-retry")).clicked() {
                *self = Self::default();
                ui.ctx().request_repaint();
                return true;
            }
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
                self.saved = Some((*edits, token.clone().unwrap_or_default()));
            } else if remove && self.remove() {
                self.pending = None;
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_cleanup_can_be_retried_without_forgetting_the_backup() {
        let (tx, rx) = mpsc::channel();
        let mut r = Recovery {
            worker: Some((tx, mpsc::channel().1)),
            saved: Some((1, "token".into())),
            ..Default::default()
        };
        let t = std::thread::spawn(move || {
            for ok in [false, true] {
                let Command::Clear(reply) = rx.recv().unwrap() else {
                    panic!()
                };
                reply.send(ok).unwrap();
            }
        });
        assert!(!r.clear());
        assert!(r.saved.is_some());
        assert!(r.clear());
        assert!(r.worker.is_none());
        t.join().unwrap();
    }

    #[test]
    fn shutdown_removes_only_the_authorized_revision_after_success() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = crate::app::App::new(&cc, Default::default(), crate::settings::Store::in_memory());
        let tab = app.repo_tab_id("shutdown-fixture");
        let (tx, rx) = mpsc::channel();
        let d = &mut app.repo_mut(tab).unwrap().diff_ui;
        d.editing = true;
        d.draft = Some("text".into());
        d.edits = 4;
        d.recovery = Recovery {
            worker: Some((tx, mpsc::channel().1)),
            saved: Some((4, "base".into())),
            ..Default::default()
        };
        app.discarding = true;
        let authorized = app.shutdown_drafts();
        app.discarding = false;
        assert_eq!(authorized.len(), 1);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)), "a failed install keeps the backup");
        let t = std::thread::spawn(move || {
            let Command::Clear(reply) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
            reply.send(true).unwrap();
        });
        app.finish_shutdown(&authorized);
        t.join().unwrap();
        assert!(app.repo(tab).unwrap().diff_ui.recovery.worker.is_none());
    }

    #[test]
    fn background_tick_saves_without_drawing_the_tab() {
        let (tx, rx) = mpsc::channel();
        let mut r = Recovery {
            worker: Some((tx, mpsc::channel().1)),
            due: Some(Instant::now()),
            ..Default::default()
        };
        r.tick(
            &egui::Context::default(),
            &Some("base".into()),
            &Some("text".into()),
            4,
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save(_,text)) if text == "text"));
    }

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
        let recovered = run("one", vec![Command::Clear(mpsc::channel().0)]).unwrap();
        assert_eq!(recovered.text, "new");
        assert_eq!(recovered.token, "base");
        assert!(run("one", vec![]).is_none());
    }
}
