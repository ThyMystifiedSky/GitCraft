//! Recover from a missing, broken or outdated Git without running an installer.
use super::{App, Body, Dialog, Field, FieldKind, Kind, Pick, Value};
use crate::app::Msg;

fn download_url() -> &'static str {
    if cfg!(windows) {
        "https://git-scm.com/install/windows"
    } else if cfg!(target_os = "macos") {
        "https://git-scm.com/install/mac"
    } else {
        "https://git-scm.com/install/linux"
    }
}

impl App {
    pub(in crate::app) fn check_git_setup(&mut self, selection: Option<String>) {
        let saved = self.settings.string("gitPath", "");
        let profile = self.settings.profile_id();
        let startup = selection.is_none();
        let program = selection.unwrap_or_else(|| saved.clone());
        self.spawn(move || {
            let result = gitcraft_core::git::check_version(&program);
            if startup {
                gitcraft_core::hosting::sync_git_credentials();
            }
            #[cfg(windows)]
            let detected = if result.is_err() {
                gitcraft_core::prefs::windows_git_installations()
            } else {
                Vec::new()
            };
            #[cfg(not(windows))]
            let detected = Vec::new();
            Msg::Apply(Box::new(move |app| {
                if app.settings.profile_id() != profile
                    || app.settings.string("gitPath", "") != saved
                {
                    return;
                }
                match result {
                    Err(error) => app.git_setup_dialog(error, program, detected),
                    Ok(()) if !startup => {
                        if program != saved {
                            app.settings.set("gitPath", program);
                            app.sync_backend();
                        }
                        // An installer may repair Git in place without changing its path.
                        app.invalidate_git_preferences();
                        app.toast(true, tr!("dialogs-git-ready"));
                    }
                    Ok(()) => {}
                }
            }))
        });
    }

    fn git_setup_dialog(&mut self, error: String, program: String, detected: Vec<String>) {
        let mut options = vec![(String::new(), tr!("prefs-use-git-on-path").to_owned())];
        for path in detected.iter().chain([&program]) {
            if !options.iter().any(|(value, _)| value == path) {
                options.push((path.clone(), path.clone()));
            }
        }
        let reason =
            if gitcraft_l10n::is_message!(&error, "core-system-git-could-not-start-requirement") {
                tr!("dialogs-git-unavailable")
            } else {
                &error
            };
        let next = if detected.iter().any(|path| path != &program) {
            tr!("dialogs-git-detected")
        } else {
            tr!("dialogs-git-instructions")
        };
        let body = Body::Form {
            intro: format!("{reason}\n\n{next}"),
            fields: vec![Field::new(
                "git",
                tr!("prefs-git-executable"),
                FieldKind::Select(options),
            )],
            grid: false,
        };
        let browse_error = error.clone();
        let browse_paths = detected.clone();
        let profile = self.settings.profile_id();
        let saved = self.settings.string("gitPath", "");
        let dialog = Dialog::new(tr!("dialogs-git-setup"), body)
            .width(560.0)
            .text_value("git", &program)
            .cancel_label(tr!("dialogs-git-later"))
            .choice(
                tr!("dialogs-git-download"),
                Kind::Default,
                move |app, values| {
                    app.open_url(download_url());
                    app.git_setup_dialog(error, values.text("git"), detected);
                },
            )
            .choice(tr!("prefs-browse"), Kind::Default, move |app, values| {
                app.git_setup_dialog(browse_error, values.text("git"), browse_paths);
                if let Some(dialog) = &app.dialog {
                    let picker =
                        craft_dialogs::FileDialog::open().title(tr!("prefs-git-executable-2"));
                    #[cfg(windows)]
                    let picker = picker.filter(tr!("prefs-executable"), &["exe"]);
                    app.pickers.ask(picker, Pick::GitExecutable(dialog.token));
                }
            })
            .choice(tr!("dialogs-git-check"), Kind::Primary, |app, values| {
                app.check_git_setup(Some(values.text("git")));
            });
        self.pending_git_setup = Some((profile, saved, Box::new(dialog)));
        self.resume_git_setup();
    }

    // A startup clone link or an already open form must keep its input.
    pub(in crate::app) fn resume_git_setup(&mut self) {
        if self.dialog.is_none()
            && self.prefs.is_none()
            && let Some((profile, saved, dialog)) = self.pending_git_setup.take()
            && self.settings.profile_id() == profile
            && self.settings.string("gitPath", "") == saved
        {
            self.show_dialog(*dialog);
        }
    }

    pub(super) fn select_git_executable(&mut self, token: u64, path: String) {
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.token == token) else {
            return;
        };
        if let Body::Form { fields, .. } = &mut dialog.body
            && let Some(Field {
                kind: FieldKind::Select(options),
                ..
            }) = fields.first_mut()
        {
            if !options.iter().any(|(value, _)| *value == path) {
                options.push((path.clone(), path.clone()));
            }
            dialog.values.0.insert("git".into(), Value::Text(path));
        }
    }
}

#[test]
fn headless_git_setup_requires_confirmation_and_ignores_stale_pickers() {
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut app = App::new(
        &cc,
        crate::app::StartOptions::default(),
        crate::settings::Store::in_memory(),
    );
    app.show_dialog(Dialog::info("Existing", "Keep this dialog"));
    let existing = app.dialog.as_ref().unwrap().token;
    app.git_setup_dialog("missing".into(), String::new(), vec!["detected".into()]);
    assert_eq!(app.dialog.take().unwrap().token, existing);
    app.resume_git_setup();
    assert!(app.pending_git_setup.is_none());
    let token = app.dialog.as_ref().unwrap().token;
    app.select_git_executable(token + 1, "stale".into());
    assert_eq!(app.dialog.as_ref().unwrap().values.text("git"), "");
    app.select_git_executable(token, "chosen".into());
    assert_eq!(app.dialog.as_ref().unwrap().values.text("git"), "chosen");
    assert_eq!(app.settings.string("gitPath", ""), "");
    assert!(download_url().starts_with("https://git-scm.com/install/"));
}

#[test]
fn headless_git_setup_retries_without_saving_a_broken_executable() {
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut settings = crate::settings::Store::in_memory();
    settings.set("gitPath", "gitcraft-fixture-missing-git");
    let mut app = App::new(&cc, crate::app::StartOptions::default(), settings);
    let wait = |app: &mut App, ready: fn(&App) -> bool| {
        let start = std::time::Instant::now();
        while !ready(app) {
            assert!(start.elapsed().as_secs() < 20);
            for message in app.inbox.take() {
                app.handle(message);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait(&mut app, |app| app.dialog.is_some());
    for path in ["gitcraft-second-missing-git", ""] {
        let token = app.dialog.as_ref().unwrap().token;
        app.select_git_executable(token, path.into());
        let mut dialog = app.dialog.take().unwrap();
        let retry = dialog.choices.pop().unwrap();
        (retry.then)(&mut app, &dialog.values);
        if !path.is_empty() {
            wait(&mut app, |app| app.dialog.is_some());
            assert_eq!(
                app.settings.string("gitPath", ""),
                "gitcraft-fixture-missing-git"
            );
        }
    }
    wait(&mut app, |app| {
        app.settings.string("gitPath", "missing").is_empty()
    });
    assert!(app.dialog.is_none());

    // Repairing Git on PATH must also discard cached failures.
    use crate::app::repo::Loaded;
    app.prefs_data.account = Some(Loaded::Failed("missing".into()));
    app.prefs = Some(Default::default());
    app.prefs.as_mut().unwrap().versions = Some(Loaded::Failed("missing".into()));
    app.check_git_setup(Some(String::new()));
    wait(&mut app, |app| app.prefs_data.account.is_none());
    assert!(app.prefs.as_ref().unwrap().versions.is_none());
}
