//! Short-lived Git/OpenSSH askpass client. No settings store, IPC listener or
//! repository window. The answer travels only over the requesting client's pipe.
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    NewHost,
    Username,
    HttpsSecret,
    SshSecret,
}

struct Prompt {
    kind: Kind,
    detail: String,
}

fn parse(raw: &str, hint: Option<&str>) -> Option<Prompt> {
    let text = raw.trim();
    if text.is_empty()
        || raw.len() > 4096
        || hint == Some("none")
        || raw.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    if hint != Some("confirm") {
        for (prefix, kind) in [
            ("Username for '", Kind::Username),
            ("Password for '", Kind::HttpsSecret),
        ] {
            if let Some(value) = text.strip_prefix(prefix) {
                let endpoint = value.strip_suffix("':")?;
                if endpoint.contains(['\n', '\r', '\t', '\\']) {
                    return None;
                }
                let url = url::Url::parse(endpoint).ok()?;
                if url.scheme() != "https" || url.password().is_some() || url.host().is_none() {
                    return None;
                }
                // URL userinfo and query strings can themselves contain credentials.
                return Some(Prompt {
                    kind,
                    detail: url.origin().ascii_serialization(),
                });
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("host identification has changed")
        || lower.contains("offending ")
        || lower.contains("host key verification failed")
        || lower.contains("possible dns spoofing")
    {
        return None;
    }
    // A generic confirmation, changed-key warning or key-update request is never
    // a first connection. Only the client can decide whether an unknown key is allowed.
    if hint == Some("confirm") || lower.contains("yes/no") || lower.contains("fingerprint") {
        return (text.starts_with("The authenticity of host '")
            && text.contains("key fingerprint is ")
            && text.contains("Are you sure you want to continue connecting (yes/no")
            && text.ends_with(")?"))
        .then(|| Prompt {
            kind: Kind::NewHost,
            detail: text.into(),
        });
    }
    // Accept only OpenSSH's user@host password prompt and its prefixed
    // keyboard-interactive form. Treat all challenge text as untrusted.
    // Never offer a local key-unlock prompt in this remote-answer dialog.
    if text.contains("://") || text.contains(['\n', '\r', '\t']) || lower.contains("passphrase") {
        return None;
    }
    let destination = if let Some(s) = text.strip_prefix('(') {
        let (host, challenge) = s.split_once(") ")?;
        if challenge.trim().is_empty() {
            return None;
        }
        host
    } else {
        text.strip_suffix("'s password:")?
    };
    let (user, host) = destination.rsplit_once('@')?;
    if user.is_empty()
        || host.is_empty()
        || destination.chars().any(char::is_whitespace)
        || destination.contains(['(', ')', '\'', '"'])
    {
        return None;
    }
    Some(Prompt {
        kind: Kind::SshSecret,
        detail: text.into(),
    })
}

struct Window {
    prompt: Prompt,
    value: String,
    focus: bool,
    response: Rc<RefCell<Option<String>>>,
}

impl Window {
    fn draw(&mut self, ui: &mut egui::Ui) {
        let trust = self.prompt.kind == Kind::NewHost;
        let label = match self.prompt.kind {
            Kind::NewHost => tr!("dialogs-ssh-verify-host"),
            Kind::Username => tr!("dialogs-git-username"),
            Kind::HttpsSecret => tr!("dialogs-git-password"),
            Kind::SshSecret => tr!("dialogs-ssh-server-response"),
        };
        ui.heading(label);
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(142.0)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(&self.prompt.detail).monospace()).wrap(),
                );
            });
        ui.add_space(8.0);
        ui.label(if trust {
            tr!("dialogs-ssh-check-fingerprint")
        } else if self.prompt.kind == Kind::SshSecret {
            tr!("dialogs-ssh-remote-answer")
        } else {
            tr!("dialogs-check-request")
        });
        let mut submit = false;
        if !trust {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.value)
                    .password(self.prompt.kind != Kind::Username)
                    .char_limit(4096)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.focus) {
                response.request_focus();
            }
            submit = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        ui.add_space(10.0);
        let valid = trust || (!self.value.is_empty() && !self.value.contains(['\r', '\n', '\0']));
        let mut cancel =
            ui.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested());
        ui.horizontal(|ui| {
            cancel |= ui.button(tr!("dialogs-cancel")).clicked();
            let accept = if trust {
                tr!("dialogs-ssh-trust")
            } else {
                tr!("dialogs-send-response")
            };
            submit |= ui.add_enabled(valid, egui::Button::new(accept)).clicked();
        });
        if cancel || submit && valid {
            if !cancel {
                self.response.replace(Some(if trust {
                    "yes".into()
                } else {
                    std::mem::take(&mut self.value)
                }));
            }
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::central_panel(ui.style())
            .inner_margin(16)
            .show(ui, |ui| self.draw(ui));
    }
}

pub(crate) fn run() -> Option<i32> {
    let language = std::env::var_os(gitcraft_core::jobs::ASKPASS_LANGUAGE)?;
    let mut args = std::env::args_os().skip(1);
    let prompt = args.next().and_then(|v| {
        parse(
            v.to_str()?,
            std::env::var("SSH_ASKPASS_PROMPT").ok().as_deref(),
        )
    });
    let Some(prompt) = prompt else { return Some(1) };
    if args.next().is_some() || !gitcraft_core::jobs::askpass_output_is_pipe() {
        return Some(1);
    }
    let language = super::chosen_language(&language.to_string_lossy());
    gitcraft_l10n::set_language(language);
    let answer = Rc::new(RefCell::new(None));
    let response = answer.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([520.0, 340.0])
            .with_min_inner_size([420.0, 320.0])
            .with_icon(crate::window_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "GitCraft",
        options,
        Box::new(move |cc| {
            super::fonts::install(&cc.egui_ctx, language.code());
            Ok(Box::new(Window {
                prompt,
                value: String::new(),
                focus: true,
                response,
            }))
        }),
    );
    if result.is_ok()
        && let Some(value) = answer.take()
    {
        let mut pipe = std::io::stdout().lock();
        if writeln!(pipe, "{value}").and_then(|_| pipe.flush()).is_ok() {
            return Some(0);
        }
    }
    Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "The authenticity of host 'test.invalid' can't be established.\nED25519 key fingerprint is SHA256:dummy.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";

    #[test]
    fn askpass_only_offers_trust_for_first_contact_with_a_fingerprint() {
        assert_eq!(parse(HOST, None).unwrap().kind, Kind::NewHost);
        for bad in [
            "REMOTE HOST IDENTIFICATION HAS CHANGED!",
            "Continue (yes/no)?",
            "The authenticity of host 'test.invalid' (yes/no)?",
        ] {
            assert!(parse(bad, Some("confirm")).is_none());
        }
        assert!(parse(HOST, Some("none")).is_none());
    }

    #[test]
    fn askpass_identifies_https_and_masks_interactive_challenges() {
        let user = parse("Username for 'https://example.invalid/team/repo': ", None).unwrap();
        assert_eq!(user.kind, Kind::Username);
        let password = parse("Password for 'https://tester@example.invalid:443': ", None).unwrap();
        assert_eq!(password.detail, "https://example.invalid");
        assert_eq!(password.kind, Kind::HttpsSecret);
        for text in [
            "tester@example.invalid's password: ",
            "(tester@example.invalid) Verification code: ",
            "(tester@example.invalid) Verification code",
        ] {
            assert_eq!(parse(text, None).unwrap().kind, Kind::SshSecret);
        }
        for bad in [
            "Enter passphrase for key 'sample':",
            "(tester@example.invalid) Enter passphrase for key 'sample':",
            "Password:",
            "(tester@example.invalid) Continue (yes/no)?",
        ] {
            assert!(parse(bad, None).is_none());
        }
        assert_eq!(
            parse(
                "Username for 'https://fingerprint.example.invalid/yes/no':",
                None
            )
            .unwrap()
            .detail,
            "https://fingerprint.example.invalid"
        );
        assert!(parse("Password for 'http://example.invalid':", None).is_none());
        assert!(parse("password for 'http://example.invalid':", None).is_none());
        assert!(parse("Password for 'https://bad:example@example.invalid':", None).is_none());
    }

    #[test]
    fn headless_askpass_masks_answers_and_submits_only_on_request() {
        let ctx = egui::Context::default();
        let mut window = Window {
            prompt: parse("Password for 'https://example.invalid':", None).unwrap(),
            response: Default::default(),
            value: String::new(),
            focus: true,
        };
        let render = |window: &mut Window, events| {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520.0, 340.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| window.draw(ui),
            );
            frame.textures_delta.clear();
            frame
                .shapes
                .into_iter()
                .filter_map(|item| match item.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        render(&mut window, vec![]);
        let painted = render(&mut window, vec![egui::Event::Text("dummy-sample".into())]);
        assert_eq!(window.value, "dummy-sample");
        assert!(painted.iter().any(|s| s.contains("example.invalid")));
        assert!(painted.iter().all(|s| !s.contains("dummy-sample")));
        assert!(window.response.borrow().is_none());
        render(
            &mut window,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(window.response.take().as_deref(), Some("dummy-sample"));
    }

    #[test]
    fn headless_askpass_escape_cancels_and_enter_cannot_trust_a_host() {
        let ctx = egui::Context::default();
        let mut window = Window {
            prompt: parse(HOST, None).unwrap(),
            response: Default::default(),
            value: String::new(),
            focus: true,
        };
        for key in [egui::Key::Enter, egui::Key::Escape] {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| window.draw(ui),
            );
            frame.textures_delta.clear();
            assert!(window.response.borrow().is_none());
        }
    }
}
