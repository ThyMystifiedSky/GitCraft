//! Small pieces the screens share: the button kinds, section headers, file status marks,
//! avatars, colour mixing and dates.

use super::icons::{self, Icon};
use super::theme::{ACCENT, ACCENT_FILL, ACCENT_FILL_HOVER, AI, BAD, GOOD, p, radius, size as sizes, space};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// The 10 graph lane colours.
pub const LANE_COLORS: [Color32; 10] = [
    Color32::from_rgb(0x23, 0xad, 0xc1),
    Color32::from_rgb(0x56, 0x8f, 0xdf),
    Color32::from_rgb(0xab, 0x78, 0xcf),
    Color32::from_rgb(0xc5, 0x7b, 0xb7),
    Color32::from_rgb(0xd7, 0x7c, 0x9b),
    Color32::from_rgb(0xd4, 0x77, 0x77),
    Color32::from_rgb(0xdc, 0x99, 0x6b),
    Color32::from_rgb(0xd5, 0xbc, 0x6d),
    Color32::from_rgb(0x91, 0xb8, 0x79),
    Color32::from_rgb(0x67, 0xb6, 0xa3),
];

pub const MODIFIED: Color32 = Color32::from_rgb(0xde, 0x9b, 0x43);
pub const REMOVED: Color32 = Color32::from_rgb(0xef, 0x7a, 0x76);
pub const SELECTED_BRANCH: Color32 = Color32::from_rgb(0x15, 0xa0, 0xbf);

pub fn lane_color(i: usize) -> Color32 {
    LANE_COLORS[i % LANE_COLORS.len()]
}

/// `color` over the app background at `amount` (CSS `color-mix`).
pub fn mix(color: Color32, amount: f32) -> Color32 {
    mix_over(color, amount, p().app)
}

pub fn mix_over(color: Color32, amount: f32, bg: Color32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 * amount + b as f32 * (1.0 - amount)).round() as u8;
    Color32::from_rgb(m(color.r(), bg.r()), m(color.g(), bg.g()), m(color.b(), bg.b()))
}

/// A stable colour for an author, from the lane colours.
pub fn author_color(email: &str) -> Color32 {
    let mut h: u32 = 0;
    for ch in email.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(ch as u32);
    }
    LANE_COLORS[(h % 10) as usize]
}

pub fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect::<String>().to_uppercase(),
        [first, .., last] => format!("{}{}", first.chars().next().unwrap_or('?'), last.chars().next().unwrap_or('?')).to_uppercase(),
    }
}

/// An author's round mark: their hosting service or Gravatar picture, or their initials on their colour, using the
/// repository host and commit id for its public author lookup.
pub fn paint_avatar_source(ui: &Ui, center: egui::Pos2, size: f32, name: &str, email: &str, source: Option<&gitcraft_core::avatars::Source>, sha: &str) {
    if let Some(picture) = super::avatars::author_texture(ui.ctx(), email, source, sha, name) {
        super::avatars::paint(ui.painter(), &picture, center, size, 1.0);
        return;
    }
    paint_initials(ui, center, size, name, email);
}

/// An author's round mark at a picture address the hosting service gave.
pub fn paint_avatar_url(ui: &Ui, center: egui::Pos2, size: f32, name: &str, avatar: &str, service: &str) {
    if !avatar.is_empty() && let Some(picture) = super::avatars::texture_url(ui.ctx(), service, avatar) {
        super::avatars::paint(ui.painter(), &picture, center, size, 1.0);
        return;
    }
    paint_initials(ui, center, size, name, name);
}

fn paint_initials(ui: &Ui, center: egui::Pos2, size: f32, name: &str, seed: &str) {
    let painter = ui.painter();
    painter.circle_filled(center, size / 2.0, author_color(&seed.trim().to_lowercase()));
    painter.text(center, Align2::CENTER_CENTER, initials(name), FontId::proportional((size * 0.42).max(7.0)), Color32::WHITE);
}

pub fn avatar_url(ui: &mut Ui, size: f32, name: &str, avatar: &str, service: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_avatar_url(ui, rect.center(), size, name, avatar, service);
    response
}

/// The button kinds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Default,
    Primary,
    Success,
    Danger,
    Ai,
}

/// A button `height` tall with `text` (and an icon), in one of the app's kinds.
pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon>, text: &str, height: f32, enabled: bool) -> Response {
    button_labeled(ui, kind, icon, text, text, height, enabled)
}

/// A button drawn with `text` but named `accessible` for screen readers.
pub fn button_labeled(ui: &mut Ui, kind: Kind, icon: Option<Icon>, text: &str, accessible: &str, height: f32, enabled: bool) -> Response {
    let c = p();
    let enabled = enabled && ui.is_enabled();
    let (size, pad) = button_metrics(height);
    let text_color = match kind {
        Kind::Danger => REMOVED,
        Kind::Default => c.fg,
        _ => Color32::WHITE,
    };
    // Tinted kinds keep the theme's text colour in light themes, where white on a pale tint is unreadable.
    let text_color = if matches!(kind, Kind::Success | Kind::Ai) && !c.dark { c.fg } else { text_color };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(size), text_color);
    let icon_w = icon.map_or(0.0, |_| size + if text.is_empty() { 0.0 } else { 6.0 });
    let width = pad * 2.0 + icon_w + galley.size().x;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), if enabled { Sense::click() } else { Sense::hover() });
    // Screen readers get what egui's own button tells them: a button, its label, whether it works.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, accessible));
    let hover = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (fill, stroke) = match kind {
        Kind::Default => (c.white(if pressed { 0.05 } else if hover { 0.11 } else { 0.07 }), c.white(if hover { 0.16 } else { 0.11 })),
        Kind::Primary => (if hover && !pressed { ACCENT_FILL_HOVER } else { ACCENT_FILL }, c.white(0.12)),
        Kind::Success => (GOOD.gamma_multiply(if hover { 0.28 } else { 0.18 }), GOOD.gamma_multiply(0.8)),
        Kind::Danger => (BAD.gamma_multiply(if hover { 0.16 } else { 0.06 }), BAD.gamma_multiply(0.8)),
        Kind::Ai => (AI.gamma_multiply(if hover { 0.28 } else { 0.18 }), AI),
    };
    let fade = if enabled { 1.0 } else { 0.4 };
    let corner = CornerRadius::same(radius::MD);
    ui.painter().rect(rect, corner, fill.gamma_multiply(fade), Stroke::new(1.0, stroke.gamma_multiply(fade)), StrokeKind::Inside);
    focus_ring(ui, &response, rect, corner);
    let mut x = rect.left() + pad;
    if let Some(icon) = icon {
        icons::paint(ui, Rect::from_min_size(pos2(x, rect.center().y - size / 2.0), Vec2::splat(size)), icon, size, text_color.gamma_multiply(fade));
        x += icon_w;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, text_color.gamma_multiply(fade));
    response
}

/// The keyboard focus ring: a 2 px accent outline just outside `rect`, shown only while `response` has
/// the focus, as on macOS and Windows 11.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, corner: CornerRadius) {
    if response.has_focus() {
        let outer = CornerRadius::from(corner.average() + 2.0);
        ui.painter().rect_stroke(rect.expand(2.0), outer, Stroke::new(2.0, ACCENT.gamma_multiply(0.8)), StrokeKind::Inside);
    }
}

/// The text size and side padding of a button `height` tall.
fn button_metrics(height: f32) -> (f32, f32) {
    let size = if height <= 20.5 { 11.0 } else if height <= 24.5 { 12.0 } else if height >= 40.0 { 14.0 } else { 13.0 };
    (size, if height <= 24.5 { 8.0 } else { 12.0 })
}

/// The width `button` takes for `text` and `icon` at `height`.
pub fn button_width(ui: &Ui, icon: Option<Icon>, text: &str, height: f32) -> f32 {
    let (size, pad) = button_metrics(height);
    let text_w = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE).size().x;
    pad * 2.0 + icon.map_or(0.0, |_| size + if text.is_empty() { 0.0 } else { 6.0 }) + text_w
}

/// A small (24 px) button.
pub fn small(ui: &mut Ui, kind: Kind, text: &str) -> Response {
    button(ui, kind, None, text, 24.0, true)
}

/// A bare icon that lights up under the pointer.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, tip: &str) -> Response {
    let c = p();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 6.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(radius::SM), c.white(if response.is_pointer_button_down_on() { 0.06 } else { 0.09 }));
    }
    focus_ring(ui, &response, rect, CornerRadius::same(radius::SM));
    let ink = if response.hovered() { c.white(1.0) } else { c.fg2 };
    icons::paint(ui, rect, icon, size, ink);
    if !tip.is_empty() { response.tip(tip) } else { response }
}

/// "✎ 3  + 1  − 2": counts of modified, added and deleted files from `x`, centred on `y`.
/// Returns the width used.
pub fn counts(ui: &Ui, painter: &egui::Painter, x: f32, y: f32, counts: [usize; 3], size: f32) -> f32 {
    let mut cx = x;
    for (i, (n, color)) in [(counts[0], MODIFIED), (counts[1], GOOD), (counts[2], REMOVED)].into_iter().enumerate() {
        if n == 0 {
            continue;
        }
        let font = super::fonts::semibold(size);
        if i == 0 {
            icons::paint(ui, Rect::from_min_size(pos2(cx, y - size / 2.0), Vec2::splat(size)), Icon::Pencil, size - 1.0, color);
            cx += size + 3.0;
        } else {
            let g = painter.layout_no_wrap(if i == 1 { "+".into() } else { "−".into() }, font.clone(), color);
            let w = g.size().x;
            painter.galley(pos2(cx, y - g.size().y / 2.0), g, color);
            cx += w + 3.0;
        }
        let g = painter.layout_no_wrap(n.to_string(), font, color);
        let w = g.size().x;
        painter.galley(pos2(cx, y - g.size().y / 2.0), g, color);
        cx += w + 10.0;
    }
    cx - x
}

/// The ✎ + − mark of a changed file.
pub fn status_mark(ui: &Ui, rect: Rect, status: char) {
    if status == 'M' {
        let r = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
        ui.painter().rect_filled(r, CornerRadius::same(radius::XS), MODIFIED.gamma_multiply(0.2));
        icons::paint(ui, r, Icon::Pencil, 10.0, MODIFIED);
        return;
    }
    let (color, ch) = match status {
        'M' => (MODIFIED, "✎"),
        'A' | '?' => (GOOD, "+"),
        'D' => (BAD, "−"),
        'R' => (ACCENT, "→"),
        'U' => (BAD, "!"),
        _ => (Color32::from_gray(0x99), "•"),
    };
    let r = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
    ui.painter().rect_filled(r, CornerRadius::same(radius::XS), color.gamma_multiply(0.2));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ch, FontId::proportional(10.0), color);
}

/// Link-coloured text that does something; underlined under the pointer.
pub fn link(ui: &mut Ui, text: &str, size: f32) -> Response {
    let c = p();
    let response = ui.add(egui::Label::new(egui::RichText::new(text).size(size).color(c.link)).sense(Sense::click()));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let r = response.rect;
        ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, c.link));
    }
    response
}

/// Text cut short with … to fit `width`.
pub fn fit_path(ui: &Ui, path: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let layout = |text: String| ui.painter().layout_no_wrap(text, font.clone(), color);
    let full = layout(path.into());
    if full.size().x <= width { return full; }
    let indices: Vec<_> = path.char_indices().map(|(i, _)| i).chain(std::iter::once(path.len())).collect();
    let length = indices.len() - 1;
    let make = |count: usize| {
        let prefix = count / 3;
        let suffix = count - prefix;
        layout(format!("{}…{}", &path[..indices[prefix]], &path[indices[length - suffix]..]))
    };
    let mut low = 0;
    let mut high = length;
    while low < high {
        let mid = (low + high).div_ceil(2);
        if make(mid).size().x <= width { low = mid; } else { high = mid - 1; }
    }
    if low == 0 { fit(ui, "…", font, color, width) } else { make(low) }
}

pub fn fit(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    super::fonts::compose_emoji(&mut job, super::fonts::use_emoji_font(ui.ctx()));
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// A chevron that turns from right to down when `open`.
pub fn chevron(ui: &Ui, rect: Rect, open: bool, size: f32, color: Color32) {
    icons::paint(ui, rect, if open { Icon::ChevronDown } else { Icon::ChevronRight }, size, color);
}

/// A collapsing header row `height` tall: chevron, title, and room on the right for `extra`.
/// Returns whether it was clicked.
pub fn section_head(ui: &mut Ui, open: bool, height: f32, title: &str, extra: impl FnOnce(&mut Ui)) -> Response {
    let c = p();
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    // An expandable heading, open or closed.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, title));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(open));
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, c.white(0.05));
    }
    chevron(ui, Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 7.5), Vec2::splat(15.0)), open, 15.0, c.white(0.9));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 5.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    extra(&mut child);
    // The title ends in an ellipsis rather than running under the buttons.
    let used = child.min_rect();
    let end = if used.width() > 0.0 { used.left() - SECTION_HEAD_GAP } else { rect.right() - 8.0 };
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_owned(), FontId::proportional(SECTION_HEAD_FONT), c.white(0.9));
    job.wrap = egui::text::TextWrapping::truncate_at_width((end - rect.left() - SECTION_HEAD_INDENT).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(rect.left() + SECTION_HEAD_INDENT, rect.center().y - galley.size().y / 2.0), galley, c.white(0.9));
    response
}

const SECTION_HEAD_FONT: f32 = 13.0;
const SECTION_HEAD_INDENT: f32 = 26.0;
const SECTION_HEAD_GAP: f32 = 8.0;

/// Whether a `section_head` titled `title` has room for a `small` button labelled `label` beside it.
pub fn section_head_fits(ui: &Ui, title: &str, label: &str) -> bool {
    let title_w = ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(SECTION_HEAD_FONT), Color32::WHITE).size().x;
    // The heading keeps 8 px at its right edge.
    SECTION_HEAD_INDENT + title_w + SECTION_HEAD_GAP + button_width(ui, None, label, 24.0) + 8.0 <= ui.available_width()
}

/// A checkbox with the label after it. The box is centred on the label's first line, and the whole row
/// (box, gap and label) answers the pointer. With an empty label only the box is allocated, so it lines up
/// with fields and buttons in a form column.
pub fn checkbox(ui: &mut Ui, value: &mut bool, label: &str, size: f32) -> Response {
    let c = p();
    let enabled = ui.is_enabled();
    let galley = (!label.is_empty()).then(|| ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(size), c.fg));
    let text_w = galley.as_ref().map_or(0.0, |g| space::SM + g.size().x);
    let height = galley.as_ref().map_or(0.0, |g| g.size().y).max(sizes::CHECK + 4.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(sizes::CHECK + text_w, height), if enabled { Sense::click() } else { Sense::hover() });
    let bx = Rect::from_min_size(pos2(rect.left(), rect.center().y - sizes::CHECK / 2.0), Vec2::splat(sizes::CHECK));
    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    paint_check(ui, bx, *value, enabled && response.hovered(), enabled);
    focus_ring(ui, &response, bx, CornerRadius::same(radius::SM));
    if let Some(galley) = galley {
        let ink = if enabled { c.fg } else { c.fg3 };
        ui.painter().galley(pos2(bx.right() + space::SM, rect.center().y - galley.size().y / 2.0), galley, ink);
    }
    let checked = *value;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, label));
    response
}

/// The box of a checkbox in `bx`: an accent square with a white tick when `checked`, an outlined field otherwise.
pub fn paint_check(ui: &Ui, bx: Rect, checked: bool, hovered: bool, enabled: bool) {
    let c = p();
    let fade = if enabled { 1.0 } else { 0.4 };
    let corner = CornerRadius::same(radius::SM);
    if checked {
        let fill = if hovered { ACCENT_FILL_HOVER } else { ACCENT_FILL };
        ui.painter().rect_filled(bx, corner, fill.gamma_multiply(fade));
        icons::paint(ui, bx, Icon::Check, bx.width() - 4.0, Color32::WHITE.gamma_multiply(fade));
    } else {
        let edge = c.white(if hovered { 0.55 } else { 0.38 });
        ui.painter().rect(bx, corner, c.field.gamma_multiply(fade), Stroke::new(1.0, edge.gamma_multiply(fade)), StrokeKind::Inside);
    }
}

/// The frame of a text field in `rect`: the field colour, a faint edge that brightens under the pointer, and
/// the accent edge while `focused`.
pub fn paint_field_frame(painter: &egui::Painter, rect: Rect, focused: bool, hovered: bool) {
    let c = p();
    let corner = CornerRadius::same(radius::MD);
    let edge = if focused { ACCENT } else if hovered { c.white(0.18) } else { c.white(0.11) };
    painter.rect(rect, corner, c.field, Stroke::new(1.0, edge), StrokeKind::Inside);
    if focused {
        // A soft second ring, as macOS draws around a focused field.
        painter.rect_stroke(rect.expand(1.5), CornerRadius::from(corner.average() + 1.5), Stroke::new(2.0, ACCENT.gamma_multiply(0.3)), StrokeKind::Inside);
    }
}

/// A single-line field with the app's look: field colour, accent border while focused.
pub fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32, height: f32, font: f32) -> Response {
    let c = p();
    let (rect, frame) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let id = ui.auto_id_with(("field", hint));
    let focused = ui.memory(|m| m.has_focus(id));
    paint_field_frame(ui.painter(), rect, focused, frame.hovered());
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new(hint).color(c.fg3))
        .font(FontId::proportional(font))
        .align(Align2::LEFT_CENTER)
        .desired_width(rect.width() - 2.0 * space::SM);
    ui.put(rect.shrink2(vec2(space::SM, 0.0)), edit)
}

/// A segmented control: a recessed track with the chosen segment raised on a thumb, as in macOS and
/// Windows 11. `width` spreads the segments evenly over that width; `None` sizes each segment to its
/// content. Returns the index of a segment clicked this frame.
pub fn segmented(ui: &mut Ui, id: egui::Id, width: Option<f32>, height: f32, items: &[(Option<Icon>, &str)], selected: usize) -> Option<usize> {
    let c = p();
    let font = FontId::proportional(if height <= sizes::CONTROL_SM { 12.5 } else { 13.0 });
    let text_w: Vec<f32> = items.iter().map(|(_, label)| ui.painter().layout_no_wrap((*label).to_owned(), font.clone(), c.fg).size().x).collect();
    let content = |i: usize| items[i].0.map_or(0.0, |_| sizes::ICON + if items[i].1.is_empty() { 0.0 } else { 6.0 }) + text_w[i];
    let natural: Vec<f32> = (0..items.len()).map(|i| content(i) + 2.0 * 10.0).collect();
    let total = width.unwrap_or_else(|| natural.iter().sum::<f32>() + 4.0);
    let (track, _) = ui.allocate_exact_size(vec2(total, height), Sense::hover());
    ui.painter().rect(track, CornerRadius::same(radius::MD), c.white(0.05), Stroke::new(1.0, c.white(0.08)), StrokeKind::Inside);
    let inner = track.shrink(2.0);
    let even = width.is_some();
    let scale = if even { inner.width() / items.len().max(1) as f32 } else { 0.0 };
    let mut x = inner.left();
    let mut clicked = None;
    for i in 0..items.len() {
        let w = if even { scale } else { natural[i] };
        let seg = Rect::from_min_size(pos2(x, inner.top()), vec2(w, inner.height()));
        x += w;
        let response = ui.interact(seg, id.with(i), Sense::click());
        let on = i == selected;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, items[i].1));
        if on {
            ui.painter().rect(seg, CornerRadius::same(radius::SM), if c.dark { c.white(0.14) } else { Color32::WHITE }, Stroke::new(1.0, c.white(0.1)), StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(seg, CornerRadius::same(radius::SM), c.white(0.05));
        }
        focus_ring(ui, &response, seg, CornerRadius::same(radius::SM));
        let ink = if on || response.hovered() { c.white(1.0) } else { c.fg2 };
        let room = content(i).min(seg.width() - 8.0);
        let mut cx = seg.center().x - room / 2.0;
        if let Some(icon) = items[i].0 {
            icons::paint(ui, Rect::from_min_size(pos2(cx, seg.center().y - sizes::ICON / 2.0), Vec2::splat(sizes::ICON)), icon, sizes::ICON, ink);
            cx += sizes::ICON + 6.0;
        }
        let text = fit(ui, items[i].1, font.clone(), ink, seg.right() - 4.0 - cx);
        ui.painter().galley(pos2(cx, seg.center().y - text.size().y / 2.0), text, ink);
        if response.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// The background of a sidebar or navigation row in `rect`: an inset rounded highlight, with a short
/// accent bar at the leading edge on the selected row, as in Windows 11 navigation and macOS sidebars.
pub fn nav_row_bg(ui: &Ui, rect: Rect, selected: bool, hovered: bool) {
    let pill = rect.shrink2(vec2(6.0, 1.0));
    list_row_bg(ui, pill, selected, hovered);
    if selected {
        let bar = Rect::from_center_size(pos2(pill.left() + 1.5, pill.center().y), vec2(3.0, (pill.height() - 14.0).max(8.0)));
        ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
    }
}

/// The background of a row in a sidebar tree, inset from the panel edges and rounded. Table-like lists
/// (the graph, file lists, diffs) keep full-width rows instead.
pub fn sidebar_row_bg(ui: &Ui, rect: Rect, selected: bool, hovered: bool) {
    list_row_bg(ui, rect.shrink2(vec2(4.0, 1.0)), selected, hovered);
}

fn list_row_bg(ui: &Ui, pill: Rect, selected: bool, hovered: bool) {
    let c = p();
    let corner = CornerRadius::same(radius::MD);
    if selected {
        ui.painter().rect_filled(pill, corner, c.selrow);
    } else if hovered {
        ui.painter().rect_filled(pill, corner, c.hoverrow);
    }
}

/// What leads a [`menu_row`]: nothing (the column stays, so labels line up), an icon, or a painted mark
/// such as a profile figure.
pub enum MenuLead<'a> {
    None,
    Icon(Icon),
    Paint(&'a dyn Fn(&Ui, Rect)),
}

/// A row in a hand-built pop-up menu, drawn as `theme::MenuRows` draws egui's: `MENU_ROW` tall, a rounded
/// neutral highlight under the pointer, then a tick column (when `column`, so every row of a menu with
/// check items keeps its label at the same x), the lead, and the label. `checked` is `Some` for a row
/// that is a choice; its tick shows while `Some(true)`, before the lead, as macOS and Windows 11 put it.
pub fn menu_row(ui: &mut Ui, lead: MenuLead<'_>, label: &str, checked: Option<bool>, column: bool) -> Response {
    menu_row_tagged(ui, lead, label, None, checked, column)
}

/// A [`menu_row`] with a [`badge`] after the label, such as the "In Use" beside the active profile.
/// The label is cut short before the badge is.
pub fn menu_row_tagged(ui: &mut Ui, lead: MenuLead<'_>, label: &str, tag: Option<&str>, checked: Option<bool>, column: bool) -> Response {
    let c = p();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), super::theme::MENU_ROW), Sense::click());
    response.widget_info(|| match checked {
        Some(on) => egui::WidgetInfo::selected(egui::Role::MenuItemRadio, true, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label),
    });
    let hover = response.hovered() || response.has_focus();
    if hover {
        ui.painter().rect_filled(rect, CornerRadius::same(radius::SM), c.white(if response.is_pointer_button_down_on() { 0.06 } else { 0.09 }));
    }
    let ink = if hover { c.white(1.0) } else { c.fg };
    let mut x = rect.left() + 8.0;
    if column {
        if checked == Some(true) {
            let tick = Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
            icons::paint(ui, tick, Icon::Check, sizes::ICON, ACCENT);
        }
        x += 16.0 + space::XS;
    }
    let slot = Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
    let has_lead = !matches!(lead, MenuLead::None);
    match lead {
        MenuLead::None => {}
        MenuLead::Icon(icon) => icons::paint(ui, slot, icon, sizes::ICON, if hover { ink } else { c.fg2 }),
        MenuLead::Paint(paint) => paint(ui, slot),
    }
    let text_x = if has_lead { slot.right() + space::SM } else { x };
    let tag = tag.map(|tag| badge_galley(ui, tag));
    let tag_room = tag.as_ref().map_or(0.0, |tag| space::SM + badge_width(tag));
    let text = fit(ui, label, FontId::proportional(13.0), ink, rect.right() - 8.0 - text_x - tag_room);
    let text_right = text_x + text.size().x;
    ui.painter().galley(pos2(text_x, rect.center().y - text.size().y / 2.0), text, ink);
    if let Some(tag) = tag {
        paint_badge(ui.painter(), pos2(text_right + space::SM, rect.center().y), tag);
    }
    response
}

/// A badge's padding beside its text, and its height.
const BADGE_PAD: f32 = 6.0;
const BADGE_HEIGHT: f32 = 16.0;

/// A badge's text: small and semibold in the accent colour (the darker accent in light
/// themes, for contrast on the pale tint).
fn badge_galley(ui: &Ui, text: &str) -> std::sync::Arc<egui::Galley> {
    let ink = if p().dark { ACCENT } else { ACCENT_FILL };
    ui.painter().layout_no_wrap(text.to_owned(), super::fonts::semibold(10.5), ink)
}

fn badge_width(galley: &egui::Galley) -> f32 {
    galley.size().x + 2.0 * BADGE_PAD
}

/// Paint a badge: `galley` (from [`badge_galley`]) on a rounded accent tint with a faint accent edge,
/// its left edge at `left_center`. Returns its rectangle.
fn paint_badge(painter: &egui::Painter, left_center: egui::Pos2, galley: std::sync::Arc<egui::Galley>) -> Rect {
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - BADGE_HEIGHT / 2.0), vec2(badge_width(&galley), BADGE_HEIGHT));
    let corner = CornerRadius::same((BADGE_HEIGHT / 2.0) as u8);
    painter.rect(rect, corner, ACCENT.gamma_multiply(0.16), Stroke::new(1.0, ACCENT.gamma_multiply(0.35)), StrokeKind::Inside);
    painter.galley(pos2(rect.left() + BADGE_PAD, rect.center().y - galley.size().y / 2.0), galley, ACCENT);
    rect
}

/// The width a pop-up menu of [`menu_row`]s needs for `labels`, at least `min`. Pop-ups grow to whatever
/// they are given, so set it with `ui.set_width` before adding rows.
/// `column` is whether the rows keep the tick column ([`menu_row`]'s `column`).
pub fn menu_width(ui: &Ui, labels: impl IntoIterator<Item = impl AsRef<str>>, column: bool, min: f32) -> f32 {
    let widest = labels.into_iter().map(|label| ui.painter().layout_no_wrap(label.as_ref().to_owned(), FontId::proportional(13.0), Color32::WHITE).size().x).fold(0.0, f32::max);
    let tick = if column { 16.0 + space::XS } else { 0.0 };
    // The tick column, the lead slot, their gaps and the row's own padding.
    (8.0 + tick + 16.0 + space::SM + widest + 8.0).max(min).ceil()
}

/// A caption over a group of rows in a pop-up menu, lined up with the rows' labels.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let c = p();
    let galley = ui.painter().layout_no_wrap(text.to_owned(), super::fonts::semibold(11.5), c.fg3);
    // Only as wide as the caption: a pop-up grows to whatever its rows ask for.
    let (rect, _) = ui.allocate_exact_size(vec2(8.0 + galley.size().x, galley.size().y + 8.0), Sense::hover());
    ui.painter().galley(pos2(rect.left() + 8.0, rect.bottom() - 2.0 - galley.size().y), galley, c.fg3);
}

/// A button that stays lit while `on`, for view options such as Inline Blame or Outline.
pub fn toggle_chip(ui: &mut Ui, on: bool, icon: Option<Icon>, text: &str, height: f32) -> Response {
    let c = p();
    let (size, pad) = button_metrics(height);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(size), c.fg);
    let icon_w = icon.map_or(0.0, |_| size + if text.is_empty() { 0.0 } else { 6.0 });
    let (rect, response) = ui.allocate_exact_size(vec2(pad * 2.0 + icon_w + galley.size().x, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    let hover = response.hovered();
    let (fill, stroke) = if on {
        (ACCENT.gamma_multiply(if hover { 0.3 } else { 0.22 }), ACCENT.gamma_multiply(0.7))
    } else {
        (c.white(if hover { 0.11 } else { 0.07 }), c.white(if hover { 0.16 } else { 0.11 }))
    };
    let corner = CornerRadius::same(radius::MD);
    ui.painter().rect(rect, corner, fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    focus_ring(ui, &response, rect, corner);
    let ink = if on || hover { c.white(1.0) } else { c.fg };
    let mut x = rect.left() + pad;
    if let Some(icon) = icon {
        icons::paint(ui, Rect::from_min_size(pos2(x, rect.center().y - size / 2.0), Vec2::splat(size)), icon, size, ink);
        x += icon_w;
    }
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    response
}

/// A combo box in the app's look: egui's, with GitCraft's chevron in place of the triangle. Its height
/// follows `interact_size.y` like a button beside it.
pub fn combo(id_salt: impl egui::AsIdSalt) -> egui::ComboBox<'static> {
    egui::ComboBox::from_id_salt(id_salt).icon(|ui, rect, visuals, open| {
        let r = Rect::from_center_size(rect.center(), Vec2::splat(sizes::ICON));
        icons::paint(ui, r, if open { Icon::ChevronUp } else { Icon::ChevronDown }, sizes::ICON, visuals.fg_stroke.color);
    })
}

/// A thin draggable bar between panels.
pub fn splitter(ui: &mut Ui, rect: Rect, id: egui::Id, vertical: bool) -> Response {
    let c = p();
    let response = ui.interact(rect.expand2(if vertical { vec2(2.0, 0.0) } else { vec2(0.0, 2.0) }), id, Sense::drag());
    let lit = response.hovered() || response.dragged();
    ui.painter().rect_filled(rect, CornerRadius::ZERO, if lit { ACCENT } else { c.line });
    if lit {
        ui.ctx().set_cursor_icon(if vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
    }
    response
}

/// A date in a format of the UI Customization preferences (`MM/DD/YYYY @ h:mm A`).
pub fn format_date(unix: i64, fmt: &str) -> String {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    let Some(d) = Local.timestamp_opt(unix, 0).single() else { return String::new() };
    let h12 = if d.hour() % 12 == 0 { 12 } else { d.hour() % 12 };
    let token = |t: &str| -> String {
        match t {
            "YYYY" => d.year().to_string(),
            "YY" => format!("{:02}", d.year() % 100),
            "MMMM" => tr!("app-month-name", month = d.month()),
            "MMM" => tr!("app-month-short", month = d.month()),
            "MM" => format!("{:02}", d.month()),
            "M" => d.month().to_string(),
            "dddd" => tr!("app-weekday-name", day = d.weekday().number_from_monday()),
            "ddd" => tr!("app-weekday-short", day = d.weekday().number_from_monday()),
            "DD" => format!("{:02}", d.day()),
            "D" => d.day().to_string(),
            "HH" => format!("{:02}", d.hour()),
            "H" => d.hour().to_string(),
            "hh" => format!("{h12:02}"),
            "h" => h12.to_string(),
            "mm" => format!("{:02}", d.minute()),
            "ss" => format!("{:02}", d.second()),
            "A" => if d.hour() < 12 { "AM" } else { "PM" }.into(),
            "a" => if d.hour() < 12 { "am" } else { "pm" }.into(),
            other => other.into(),
        }
    };
    const TOKENS: [&str; 18] = ["YYYY", "YY", "MMMM", "MMM", "MM", "M", "dddd", "ddd", "DD", "D", "HH", "H", "hh", "h", "mm", "ss", "A", "a"];
    let mut out = String::new();
    let mut rest = fmt;
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('[')
            && let Some(end) = stripped.find(']')
        {
            out.push_str(&stripped[..end]);
            rest = &stripped[end + 1..];
            continue;
        }
        match TOKENS.iter().find(|t| rest.starts_with(**t)) {
            Some(t) => {
                out.push_str(&token(t));
                rest = &rest[t.len()..];
            }
            None => {
                let ch = rest.chars().next().unwrap_or(' ');
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
    }
    out
}

/// The timeline labels ("yesterday", "3 weeks ago"): which row (newest first) gets which.
pub fn timeline(times: &[i64], now: i64) -> std::collections::HashMap<usize, String> {
    use chrono::{Datelike, Local, TimeZone};
    let mut marks: Vec<(i64, String)> = Vec::new();
    for n in 1..=23 {
        marks.push((now - 3600 * n, tr!("app-time-hours-ago", count = n)));
    }
    for n in 1..=6 {
        marks.push((now - 86400 * n, tr!("app-time-days-ago", count = n)));
    }
    for n in 1..=4 {
        marks.push((now - 604800 * n, tr!("app-time-weeks-ago", count = n)));
    }
    if let Some(today) = Local.timestamp_opt(now, 0).single() {
        let at = |year: i32, month0: i32| -> Option<i64> {
            let (y, m) = (year + month0.div_euclid(12), month0.rem_euclid(12) as u32 + 1);
            let last = (28..=31).rev().find(|d| chrono::NaiveDate::from_ymd_opt(y, m, *d).is_some())?;
            let date = chrono::NaiveDate::from_ymd_opt(y, m, today.day().min(last))?;
            Local.from_local_datetime(&date.and_hms_opt(0, 0, 0)?).earliest().map(|d| d.timestamp())
        };
        for n in 1..=11 {
            if let Some(t) = at(today.year(), today.month0() as i32 - n) {
                marks.push((t, tr!("app-time-months-ago", count = n)));
            }
        }
        for n in 1..=6 {
            if let Some(t) = at(today.year() - n, today.month0() as i32) {
                let text = if n == 6 { tr!("app-time-years-or-more-ago", count = n) } else { tr!("app-time-years-ago", count = n) };
                marks.push((t, text));
            }
        }
    }
    let mut out = std::collections::HashMap::new();
    if times.is_empty() {
        return out;
    }
    for (date, text) in marks {
        if let Some(i) = times.iter().position(|t| *t < date) {
            out.insert(i, text);
        }
    }
    out
}

/// The tooltip's look: white text on a black, rounded box, the same in every theme.
pub fn tooltip_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(0, 0, 0))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(90) })
}

/// Tooltips in GitCraft's style: `.tip(text)` in place of egui's `.on_hover_text(text)`.
pub trait Tip {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self;
}

impl Tip for Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Response {
        let text: egui::WidgetText = text.into();
        describe(&self, text.text());
        let mut tooltip = egui::Tooltip::for_enabled(&self);
        tooltip.popup = tooltip.popup.frame(tooltip_frame());
        tooltip.show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.style_mut().visuals.override_text_color = Some(Color32::WHITE);
            ui.add(egui::Label::new(text));
        });
        self
    }
}

/// The tooltip text as the widget's accessible description, and its name when it has none (an
/// icon-only button), as egui does for its own tooltips.
fn describe(response: &Response, text: &str) {
    if response.ctx.has_accesskit_node(response.id) {
        response.ctx.accesskit_node_builder(response.id, |node| {
            if node.description().is_none() {
                node.set_description(text);
            }
            if node.role() != egui::accesskit::Role::Label && node.labelled_by().is_empty() && node.label().is_none_or(str::is_empty) {
                node.set_label(text);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_follow_the_format_tokens_and_literals() {
        use chrono::{Local, TimeZone};
        let t = Local.with_ymd_and_hms(2024, 3, 7, 15, 4, 5).unwrap().timestamp();
        assert_eq!(format_date(t, "MM/DD/YYYY @ h:mm A"), "03/07/2024 @ 3:04 PM");
        assert_eq!(format_date(t, "MMMM D, YYYY [at] HH:mm"), "March 7, 2024 at 15:04");
    }

    #[test]
    fn initials_and_mixing() {
        assert_eq!(initials("Ada Byron Lovelace"), "AL");
        assert_eq!(initials("sam"), "SA");
        assert_eq!(initials("  "), "?");
        assert_eq!(mix_over(Color32::WHITE, 0.5, Color32::BLACK), Color32::from_rgb(128, 128, 128));
    }

    #[test]
    fn timeline_marks_the_first_older_row() {
        let now = 1_700_000_000;
        let rows = [now - 10, now - 2 * 86400 - 5, now - 3 * 86400];
        let marks = timeline(&rows, now);
        assert_eq!(marks.get(&1).map(String::as_str), Some("2 days ago"));
        assert!(!marks.contains_key(&0));
    }
}
