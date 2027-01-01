//! The first-run checkbox is only a draft. Neither dismissal nor drawing the
//! dialog changes the installation's saved decision.
use super::{App, Body, Dialog, Kind, Ui, Value, widgets};
use crate::app::theme::{p, space, text};
use egui::{Label, RichText};

fn prompt() -> Dialog {
    Dialog::new(tr!("dialogs-help-improve-gitcraft"), Body::Telemetry)
        .width(520.0)
        .flag_value("share", true)
        .cancel_label(tr!("dialogs-ask-next-time"))
        .choice(tr!("prefs-privacy-decline"), Kind::Default, |app, _| {
            app.choose_telemetry(false);
        })
        .choice(tr!("dialogs-save-choice"), Kind::Default, |app, values| {
            app.choose_telemetry(values.flag("share"));
        })
}

impl App {
    pub(in crate::app) fn offer_telemetry(&mut self) {
        if !self.telemetry.pending() {
            // Another window may have saved a decision while this was open.
            if matches!(self.dialog.as_ref().map(|d| &d.body), Some(Body::Telemetry)) {
                self.dialog = None;
            }
        } else if !self.telemetry_prompt_shown && self.dialog.is_none() && self.prefs.is_none() {
            self.telemetry_prompt_shown = true;
            self.show_dialog(prompt());
        }
    }

    pub(in crate::app) fn choose_telemetry(&mut self, share: bool) {
        if !self.telemetry.choose(share) {
            self.toast(false, tr!("prefs-privacy-save-failed"));
        }
    }

    pub(super) fn draw_telemetry_prompt(&mut self, ui: &mut Ui, dialog: &mut Dialog) {
        let c = p();
        ui.spacing_mut().item_spacing.y = space::MD;
        ui.add(Label::new(RichText::new(tr!("dialogs-telemetry-purpose")).size(text::BODY).color(c.fg)).wrap());
        ui.add(Label::new(RichText::new(tr!("prefs-privacy-scope")).size(text::BODY).color(c.fg)).wrap());
        if !self.telemetry.available() {
            widgets::callout(None).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(tr!("prefs-privacy-pending")).size(text::BODY).color(c.fg2)).wrap());
            });
        }
        let mut share = dialog.values.flag("share");
        let response = widgets::checkbox(ui, &mut share, tr!("prefs-share-usage-statistics"), text::BODY);
        if dialog.first_frame {
            response.request_focus();
        }
        if response.changed() {
            dialog.values.0.insert("share".into(), Value::Flag(share));
        }
        ui.add(Label::new(RichText::new(tr!("dialogs-telemetry-change")).size(text::SMALL).color(c.fg2)).wrap());
        let mut expanded = dialog.values.flag("details");
        let label = if expanded { tr!("dialogs-hide-telemetry-details") } else { tr!("prefs-telemetry-documentation") };
        if widgets::link(ui, label, text::BODY).clicked() {
            expanded = !expanded;
            dialog.values.0.insert("details".into(), Value::Flag(expanded));
        }
        if expanded {
            self.telemetry_documentation(ui);
        }
    }

    /// The same document as this build, readable without opening a website.
    pub(in crate::app) fn telemetry_documentation(&mut self, ui: &mut Ui) {
        if let Some(url) = crate::app::markdown::show(ui, include_str!("../../../../../TELEMETRY.md"), "") {
            self.open_url(&url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::StartOptions, settings::Store};
    use egui::{Context, Event, Key};

    #[test]
    fn telemetry_keyboard_changes_a_draft_and_escape_discards_it() {
        let ctx = Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, StartOptions::default(), Store::in_memory());
        app.offer_telemetry();
        assert!(app.dialog.is_none(), "picture-taking runs are isolated");
        app.dialog = Some(prompt());
        let render = |app: &mut App, key: Option<Key>| {
            let events = key
                .into_iter()
                .map(|key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 520.0))),
                    events,
                    ..Default::default()
                },
                |_| app.draw_dialog(&ctx),
            );
            output.textures_delta.clear();
        };
        render(&mut app, None);
        render(&mut app, None);
        assert!(app.dialog.as_ref().unwrap().values.flag("share"));
        render(&mut app, Some(Key::Space));
        assert!(!app.dialog.as_ref().unwrap().values.flag("share"));
        render(&mut app, Some(Key::Escape));
        assert!(app.dialog.is_none());
        assert!(!app.telemetry.enabled());
    }

    #[test]
    fn telemetry_upgrade_preserves_settings_and_only_prompts_until_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let legacy = serde_json::json!({"settings": {
            "workspaces": [{"id": "project"}], "theme": "light", "rememberTabs": false
        }, "recent": ["sample-repo"]})
        .to_string();
        std::fs::write(&path, &legacy).unwrap();
        let launch = || {
            let cc = eframe::CreationContext::_new_kittest(Context::default());
            let mut app = App::new(&cc, StartOptions::default(), Store::open_at(path.clone()));
            app.offer_telemetry();
            app
        };
        let mut app = launch();
        if app.telemetry.managed() {
            assert!(app.dialog.is_none());
            return;
        }
        assert!(app.dialog.take().unwrap().values.flag("share"));
        app.offer_telemetry();
        assert!(app.dialog.is_none());
        for enable in [false, true] {
            let mut app = launch();
            if !enable {
                let mut dialog = app.dialog.take().unwrap();
                assert!(dialog.values.flag("share"));
                (dialog.choices.remove(0).then)(&mut app, &dialog.values);
            } else {
                assert!(!app.telemetry.undecided() && !app.telemetry.enabled());
                app.choose_telemetry(true);
            }
            assert_eq!(app.telemetry.enabled(), enable, "choice was not saved");
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(dir.path().join("telemetry.json")).unwrap()).unwrap();
            assert_eq!(saved["choice"], if enable { "enabled" } else { "disabled" });
            let restarted = launch();
            assert!(restarted.dialog.is_none());
            assert_eq!(restarted.telemetry.enabled(), enable);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
        }
    }
}
