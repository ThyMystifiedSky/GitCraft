//! Format the editor's current buffer on request. The returned text is previewed
//! before it can become a draft. Only the existing Save action writes the file.
use super::{App, Kind, editor_id};
use crate::app::dialogs::{Body, Dialog};

pub(super) fn start(app: &mut App, tab: u64, editor: u64, edits: u64, source: String) {
    let executable = app.settings.string("formatterPath", "");
    let args = app.settings.string("formatterArgs", "");
    let Some(repo) = app.repo_mut(tab) else {
        return;
    };
    let diff = &mut repo.diff_ui;
    if !diff.editing
        || diff.saving
        || diff.formatting
        || diff.editor != editor
        || diff.edits != edits
    {
        return;
    }
    diff.formatting = true;
    let token = diff.token.clone();
    app.spawn(move || {
        let result = gitcraft_core::external::format_buffer(&executable, &args, &source);
        crate::app::Msg::Apply(Box::new(move |app| {
            let Some(repo) = app.repo_mut(tab).filter(|r| r.diff_ui.editor == editor) else {
                return;
            };
            repo.diff_ui.formatting = false;
            let current = move |app: &App| {
                app.active == tab
                    && !app.update.installing()
                    && app.repo(tab).is_some_and(|repo| {
                        let d = &repo.diff_ui;
                        d.editing
                            && !d.saving
                            && d.editor == editor
                            && d.edits == edits
                            && d.token == token
                            && repo.ui.diff == d.target
                    })
            };
            if !current(app) || app.dialog.is_some() {
                return;
            }
            let formatted = match result {
                Err(error) => {
                    app.dialog = Some(Dialog::info(tr!("diff-formatter-error"), &error));
                    return;
                }
                Ok(text) if text == source => {
                    app.toast(true, tr!("diff-formatter-unchanged"));
                    return;
                }
                Ok(text) => text,
            };
            let rows: Vec<_> = formatted.lines().map(str::to_owned).collect();
            let body = Body::Custom(Box::new(move |_, ui| {
                ui.label(tr!("diff-formatter-review"));
                egui::ScrollArea::both().max_height(380.0).show_rows(
                    ui,
                    ui.text_style_height(&egui::TextStyle::Monospace),
                    rows.len(),
                    |ui, range| {
                        for row in &rows[range] {
                            ui.add(egui::Label::new(egui::RichText::new(row).monospace()).extend());
                        }
                    },
                );
                false
            }));
            app.dialog = Some(
                Dialog::new(tr!("diff-formatter-title"), body)
                    .width(700.0)
                    .choice(tr!("diff-formatter-apply"), Kind::Primary, move |app, _| {
                        if !current(app) {
                            app.toast(false, tr!("diff-the-editor-changed-review-the-file"));
                            return;
                        }
                        let id = editor_id(editor);
                        let mut state =
                            egui::TextEdit::load_state(&app.ctx, id).unwrap_or_default();
                        let mut undo = state.undoer();
                        undo.add_undo(&(state.cursor.char_range().unwrap_or_default(), source));
                        let cursor = egui::text::CCursorRange::default();
                        undo.add_undo(&(cursor, formatted.clone()));
                        state.set_undoer(undo);
                        state.cursor.set_char_range(Some(cursor));
                        state.store(&app.ctx, id);
                        if let Some(repo) = app.repo_mut(tab) {
                            let d = &mut repo.diff_ui;
                            d.draft = Some(formatted);
                            d.edits += 1;
                            d.cursors.clear();
                            d.folds.unfold_all();
                            d.editor_positions = None;
                            d.find.source_changed();
                        }
                    }),
            );
        }))
    });
}
