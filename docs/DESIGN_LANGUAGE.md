# GitCraft design language

This guide describes how GitCraft's interface looks and how to build screens and components that match it. GitCraft draws its own interface with egui, so nothing comes from the operating system's toolkit. The aim is for GitCraft to feel at home next to current macOS and Windows 11 apps: calm neutral surfaces, one accent colour, soft rounded controls, clear focus, and content that lines up.

The tokens are in [theme.rs](../crates/gitcraft/src/app/theme.rs) and the shared components in [widgets.rs](../crates/gitcraft/src/app/widgets.rs) and [ctxmenu.rs](../crates/gitcraft/src/app/ctxmenu.rs). Use them instead of writing out numbers and painters again. If a screen needs something the components don't offer, extend the component and update this guide in the same change. Every value a screen shows comes either from a token or a shared component, or it is listed under [Exceptions](#exceptions).

## Principles

1. **Content first.** Repository data such as the graph, diffs and files is the subject. The chrome stays quiet: neutral surfaces, thin edges, and no decoration that doesn't tell the user something.
2. **One accent.** Blue marks what is selected or focused, and the main action. Green, red, amber and purple keep their meanings: success or added, danger or removed, modified or warning, and AI. Never use colour as the only signal; pair it with an icon, a mark or text.
3. **Everything lines up.** Controls in a row share a height and a centre line. A label is centred on the first line of the control it describes. Edges follow the 4 px grid.
4. **Same thing, same look.** A segmented control, a checkbox or a text field looks and behaves the same in every panel, dialog and preference page.
5. **Every theme, every language.** Check each change in the dark, light and high-contrast themes, and with long translations (`--language pseudo`). Text must never be cut without an ellipsis or overflow its control.

## Tokens

### Colour

Take colours from the palette, `theme::p()`; never write raw hex values in a screen. The palette is a set of layered neutral surfaces. In dark themes the back layer is the darkest; in light themes it is the lightest.

| Token | Use |
| --- | --- |
| `app` | The window canvas: the graph, editors and the preference page. |
| `panel`, `panel2` | Side panels, dialogs and cards on the canvas, and a second layer inside them, such as a dialog's sidebar. |
| `toolbar`, `tabs`, `titlebar`, `menubar` | The window chrome around the content. |
| `field` | The inside of text fields, text areas and unchecked checkboxes. |
| `menu_bg` | Menus, tooltips and the command palette, raised above panels. |
| `line`, `line2` | Separators, and edges that need to read more strongly. |
| `fg`, `fg2`, `fg3` | Body text; secondary text such as help and captions; placeholder and quiet meta text. |
| `selrow`, `hoverrow` | Selected and hovered rows. |
| `link` | Text that opens something. |

`p().white(a)` and `p().black(a)` are the theme's ink and shade at an opacity. Ink is white in dark themes and near-black in light ones, so `c.white(0.08)` is a faint fill in every theme. This also means **`c.white(1.0)` is not white in a light theme**: on a solid accent or colour fill, use `Color32::WHITE`.

| Constant | Use |
| --- | --- |
| `ACCENT` | Focus rings, the edge of a focused field, selection outlines, ticks and small marks. |
| `ACCENT_FILL`, `ACCENT_FILL_HOVER` | Solid fills under white text: primary buttons, checked checkboxes, the selected command, notification counts. They keep at least 4.5:1 contrast with white, and a test checks it. |
| `GOOD`, `BAD`, `WARN`, `AI` | Status: success or added, danger or error, warning, AI. |
| `widgets::MODIFIED`, `widgets::REMOVED` | Modified files (the same as `WARN`) and removed lines or files: a softer red that reads as text. |
| `MERGED` | Merged pull requests, in the hosting services' purple. |
| `MATCH` | Search hits, in the graph and the diff minimap. |
| `widgets::SELECTED_BRANCH`, `widgets::LANE_COLORS` | Graph lanes and the checked-out branch. |
| `SCRIM` | The dimmed window behind a dialog or the command palette. |
| `CLOSE_HOVER` | The red of the custom title bar's close button under the pointer, as on Windows. |

Status colours work as a tint (`gamma_multiply(0.15–0.3)`) with an edge or text in the full colour, not as large solid areas.

Contrast targets:
- Text must reach 4.5:1 against its background.
- Body text must reach 7:1 against the panels; `every_theme_keeps_text_readable_on_its_panels` checks the palette.
- Non-text marks such as edges and focus rings must reach 3:1.

### Type

GitCraft uses the bundled proportional and monospace fonts from [fonts.rs](../crates/gitcraft/src/app/fonts.rs). Every text size comes from `theme::text`; a test checks that this table matches it.

| Token | Size | Role |
| --- | --- | --- |
| `MICRO` | 10.5 | Badges (semibold), and counts squeezed into a dense row. |
| `CAPTION` | 11.5 | Help under a control, captions, timestamps and other meta. In semibold, it is the caption over a group of rows, a menu heading or a column header. Buttons at `CONTROL_XS`. |
| `SMALL` | 12 | Secondary text, links, compact controls and their fields, and buttons at `CONTROL_SM`. |
| `ROW` | 12.5 | Rows of dense data lists: the graph, history, file and repository lists. |
| `BODY` | 13 | Body text, menu items, tabs, form labels, buttons and fields at `CONTROL` and `CONTROL_LG`, section headers, checkbox labels in forms. |
| `TITLE` | 14 | Dialog, card and detail titles, in semibold. Buttons 40 px tall, on start screens. |
| `PAGE` | 18 | Page titles, such as a preference section, in semibold. |
| `CODE` | 12 | Monospace: code, diffs, paths that need columns, SHAs. |
| `CODE_SM` | 11 | Monospace inside meta lines: short SHAs, shortcut chips, line numbers, hunk headers. |

egui's text styles follow the same scale: `Heading` is `TITLE`, `Body` and `Button` are `BODY`, `Small` is `CAPTION`, and `Monospace` is `CODE`.

- Use monospace only for text that is code or Git data. Labels, statuses such as "Unstaged" and button text are proportional.
- Emphasise with weight (`fonts::semibold`) or colour, not with `RichText::strong` or with small size jumps.
- Use sentence or title case as the English catalog already does. Don't upper-case text in code: translations decide their own case.

### Space

Use the `theme::space` steps, which are all on a 4 px grid:

| Token | Value | Use |
| --- | --- | --- |
| `XS` | 4 | Between an icon and its label, and inside tight groups. |
| `SM` | 8 | Between a control and its label, between controls in a row, and the side padding of fields and compact buttons. |
| `MD` | 12 | Inside cards and pop-ups, and the side padding of buttons at `CONTROL` or larger. |
| `LG` | 16 | Between groups, and around dialog content. |
| `XL` | 24 | Between sections of a page. |
| `CHIP` | 6 × 2 | The padding inside a badge or chip: the one step off the grid. |

### Radius

Each kind of element has one radius from `theme::radius`, and larger surfaces get larger radii, as in macOS and Windows 11:

| Token | Value | Use |
| --- | --- | --- |
| `XS` | 3 | Marks inside a row: file status marks, counters, progress bars. |
| `SM` | 4 | Parts of a control: checkboxes, chips, branch labels, the thumb of a segmented control, the hover of an icon button, menu-row highlights. |
| `MD` | 6 | Controls: buttons, fields, combo boxes, segmented tracks, tooltips, selected sidebar rows. |
| `LG` | 8 | Raised surfaces: menus, pop-ups, combo lists, cards, the command palette. |
| `XL` | 10 | Dialogs, the window frame and other window-sized surfaces. |
| `pill(h)` | h / 2 | Fully rounded ends: badges, grips, accent bars, notification counts. |

Full-width structural areas such as panels, toolbars and table rows stay square.

### Size

| Token | Value | Use |
| --- | --- | --- |
| `size::CONTROL_XS` | 20 | Actions inside a list row or a hunk header, where a compact control doesn't fit. |
| `size::CONTROL_SM` | 24 | Compact controls: panel headers, pane toolbars, search fields over lists. |
| `size::CONTROL` | 28 | Forms: preferences, dialogs, setup screens. |
| `size::CONTROL_LG` | 32 | The main action at the bottom of a panel or dialog, the start screen's buttons, the palette's field. |
| `size::ROW` | 24 | A row of a list or tree: files, branches, remotes. |
| `size::BAR` | 30 | A panel header or a toolbar inside a pane. |
| `size::NAV_ROW` | 32 | A row of a navigation sidebar, such as the preference sections or the clone dialog's sources. |
| `MENU_ROW` | 26 | A row of a menu, a context menu or a combo list. |
| `size::CHECK` | 16 | A checkbox's box, and the tick column of menus. |
| `size::ICON` | 14 | Icons beside text, and icon buttons; 16 for icons that stand alone. |

egui's own widgets (labels, combo boxes, sliders) keep a 22 px `interact_size.y` so that dense panels keep their rows. Where a row mixes them with GitCraft's controls, raise the height for that row with `ui.spacing_mut().interact_size.y = size::CONTROL_SM`, or `size::CONTROL` in a form as the preferences and dialogs do.

### Elevation

Surfaces are separated first by tone and a 1 px edge, and by a shadow only when they float:

- **Flat:** panels, toolbars and cards. A tone step from what is behind them, with an optional `line` edge and no shadow.
- **Raised:** menus, pop-ups and combo lists use `menu_bg`, a `line2` edge, an `LG` radius and `popup_shadow`. Tooltips (`widgets::tooltip_frame`) use the same surface with an `MD` radius and a smaller shadow.
- **Overlay:** dialogs. `window_shadow` and an `XL` radius, over the `SCRIM`.

Don't stack shadows or draw them inside panels.

## States

Every component paints these states the same way, and a custom one must match them. Ink opacities are `c.white(a)`:

| Kind | Rest | Hover | Pressed |
| --- | --- | --- | --- |
| Default button, toggle chip off | fill 0.07, edge 0.11 | fill 0.11, edge 0.16 | fill 0.05 |
| Primary button | `ACCENT_FILL` | `ACCENT_FILL_HOVER` | `ACCENT_FILL` |
| Success, Ai, Danger button | tint 0.18 (Danger 0.06) | tint 0.28 (Danger 0.16) | as at rest |
| Toggle chip and icon toggle on | `ACCENT` 0.22, edge 0.7 | `ACCENT` 0.30 | `ACCENT` 0.18 |
| Icon button, icon toggle off, menu row | bare | fill 0.09 | fill 0.06 |
| egui widgets (global style) | fill 0.08 | fill 0.13 | fill 0.06 |
| Segment that isn't chosen | bare | fill 0.05 | fill 0.03 |
| List and sidebar row | bare | `hoverrow` | `hoverrow` |

- **Focus:** keyboard focus shows a 2 px ring, `ACCENT` at 80 %, just outside the control (`widgets::focus_ring`). Every clickable shows it; a focused field shows an `ACCENT` edge with a soft second ring instead. In menus, the focused row is highlighted like the row under the pointer.
- **Disabled:** the whole control fades to `widgets::DISABLED` (40 %), ignores the pointer, and reports itself as disabled. Components follow `ui.is_enabled()`, so wrap a disabled group in `ui.add_enabled_ui(false, …)` rather than passing a flag to each control.
- **Selected:** `selrow` for rows, the raised thumb for segments, an accent tick in menus, `ACCENT_FILL` for checks.
- **Pointer:** the pointing hand appears only on links: `widgets::link`, and text styled like one in `c.link`, such as the moved-line pills of a diff. Buttons, rows and toggles keep the arrow, as on macOS and Windows 11.
- **Motion:** none beyond egui's defaults. State changes are immediate.

## Components

Each of these paints its states, shows the focus ring and reports its role to screen readers, so a hand-painted copy will drift.

### Buttons: `widgets::button`, `button_labeled`, `small`, `icon_button`

Pick a `Kind` by meaning:

- **Default:** a neutral raised fill with a faint edge, for most actions.
- **Primary:** a solid accent fill with white text, for the one main action of a dialog or form, such as Clone, Create Branch or Save. Use at most one per view, and never to show which choice is current: that is what a segmented control or a toggle chip is for.
- **Success** and **Ai:** a tint with a coloured edge, for the main action of the commit panel and for AI actions.
- **Danger:** a red tint with red text, for destructive actions. Confirm them in a dialog.

Pass a height from `theme::size`; the text size and padding follow from it (see [Type](#type)). `small` is a `CONTROL_SM` button. Put an icon before the text, not after it. An icon-only button, such as the AI button, uses `button_labeled` with empty text and an accessible name.

`icon_button` is a bare icon that shows a fill under the pointer. Its target is at least 20 × 20 px, and its tooltip is also its accessible name.

### Toggles: `widgets::toggle_chip`, `icon_toggle`, `segmented`

- **`toggle_chip`** is an option that stays on, such as Inline Blame, Outline, Aa or Fit. It looks like a Default button and turns accent-tinted while on. Use it in toolbars instead of `toggle_value`, and use a checkbox when the setting is part of a form.
- **`icon_toggle`** is the icon-only version for a dense toolbar, such as the diff view's display toggles. It is bare like an icon button while off.
- **`segmented`** shows two to five mutually exclusive views or values, such as Path or Tree, HTTPS or SSH, or Side by Side or Overlay. It is a recessed track with the chosen segment raised on a thumb. Pass a width to spread the segments evenly, or `None` to size them to their labels. Use it instead of `selectable_label` rows, hand-painted halves or a row of buttons with a Primary one.

### Checkbox: `widgets::checkbox`

A 16 px rounded box. Unchecked, it is an outlined field; checked, it is an `ACCENT_FILL` square with a white tick. The box is centred on its label's line and the whole row toggles it. When disabled, the box and label fade together. Write the label as a sentence that reads correctly when checked, and put help text below it, not inside it. For a checkbox drawn inside a custom row, such as the conflict tool's line picks, paint it with `widgets::paint_check` so it matches. Don't use `ui.checkbox`.

### Text fields: `widgets::field`, `field_with_id`, `masked_field`, `text_area`, `paint_field_frame`

The field colour, an `MD` radius, an edge that brightens under the pointer, and an `ACCENT` edge with a soft outer ring while focused. The placeholder is `fg3`, and it says what to type rather than what the field is called.

- `field` is single-line, and its text size follows its height: `SMALL` at `CONTROL_SM`, `BODY` above.
- Use `field_with_id` when other code focuses the field or checks its focus.
- `masked_field` hides a password or token.
- `text_area` is the multi-line field. Pass `code` for monospace.
- Custom fields, such as a search box with an icon, paint their frame with `paint_field_frame`, passing whether the pointer is over it, and put a `TextEdit` with `Frame::NONE` inside.

Don't add a bare `egui::TextEdit` with egui's frame.

### Combo boxes: `widgets::combo`

egui's combo box with GitCraft's chevron. It takes its height from `interact_size.y`, which forms raise to `size::CONTROL`, so it lines up with fields beside it. Fill it with `selectable_value`. Don't use `egui::ComboBox` directly.

### Links: `widgets::link`, `link_strong`

Link-coloured text that underlines under the pointer and shows the pointing hand. It reports the Link role. `link_strong` is the semibold version for the start screen. Don't use `ui.link` or `ui.hyperlink`.

### Badges: `widgets::badge`, `paint_badge`

A short tag after a name, such as "In Use", "Private", "Locked", an ahead/behind count, or "partially staged". It is semibold `MICRO` text in a 16 px pill (`space::CHIP` padding, a 16 % tint, and an edge at 35 %) in one `Tone`:

- **Accent:** what is current or in use. Light themes use the darker `ACCENT_FILL` for contrast.
- **Warn:** something that needs attention: locked, upstream gone.
- **Neutral:** plain facts: private, counts, partially staged.

In a layout, use `badge`. In a painted row, measure with `badge_galley` and `badge_width`, then draw with `paint_badge`.

### Rows and navigation: `widgets::nav_row_bg`, `sidebar_row_bg`, `clickable`

- **Navigation sidebars**, such as the preference sections and the clone dialog's sources, use `nav_row_bg` at `NAV_ROW`: an inset rounded highlight, with a short accent pill on the selected row as in Windows 11 navigation.
- **Sidebar trees**, such as branches, remotes and worktrees, use `sidebar_row_bg` at `ROW`: the same inset highlight without the bar, as in macOS sidebars.
- **Table-like lists**, such as the graph, file lists and diff lines, keep full-width square rows so that columns and lines stay continuous.

A painted row or mark that no component fits uses `widgets::clickable(ui, rect, id, role, label, corner)`. It senses the click, reports the role and label, and shows the focus ring; you paint the content yourself, using the response for the hover and pressed states. If you need drag as well, use `ui.interact` and add `widget_info` and `focus_ring` yourself.

### Section headers: `widgets::section_head`

A collapsible header with a chevron, a `BODY` title and optional trailing actions. The actions are `small` buttons. Check the room with `section_head_fits`, and drop to an icon or a menu when the title would be cut. Use it instead of `egui::CollapsingHeader`.

### Menus

Menus come from craft-menu, and pop-ups and combo lists from `egui::Popup`. They all float on the raised surface (see [Elevation](#elevation)). Their rows are styled in one place, `MenuRows` in `theme.rs`, which applies to every egui button inside a pop-up but not to the menu bar:

- Rows are `MENU_ROW` tall, with 8 px of room on each side and an `SM` highlight with no border.
- The row under the pointer or with keyboard focus gets a neutral fill. The current choice in a combo list gets a soft accent tint (`ACCENT` at 20 %, or 30 % under the pointer) with normal text, not an outline.
- Shortcuts stay right-aligned in the secondary colour, groups are divided by separators, and a destructive item keeps its red text.

**One leading column.** A menu row has at most one column before its label. That column holds an icon, or a tick in a menu of choices without icons, never both. Every row of a menu keeps the column so that the labels line up. Never type a `✓` into a label.

- **On/off options and choices in `ctxmenu` menus:** `ctxmenu::check(label, on, run)` for an entry, or `ctxmenu::check_row(ui, label, on, choice)` in a hand-built pop-up. A row with `on: None` keeps the column empty, and `ctxmenu::check_sub` opens a submenu from such a row. Screen readers hear a check item, or with `choice` a radio item.
- **Hand-built menus of one-of-a-set choices**, such as the zoom presets: `widgets::menu_row` with a `MenuLead` and `column: true`, which screen readers hear as a radio item. Size the pop-up with `widgets::menu_width`, and put `widgets::menu_heading` (semibold `CAPTION`) over a group.
- **When the rows already have icons**, mark the current one with a badge after its label using `widgets::menu_row_tagged`, as the profile menu does with "In Use".
- **The menu bar:** craft-menu only draws text, so `menu.rs` keeps one leading column free in every row and paints into it after the menus are drawn. A check item that is on gets the accent tick; craft-menu's own mark is a space that only tells the row apart. Each File, Edit and Help item gets an icon. When you add an item to one of those menus, give its command an icon in `item_icon`; a test fails until you do.

### Tooltips

Use `.tip(text)` from `widgets::Tip`, never `on_hover_text`. It draws the themed tooltip surface. Keep a tooltip to one sentence, and name the shortcut when there is one.

### Notifications

A toast is a `panel2` card with an `LG` radius and an edge in its status colour. It has a painted status icon (`CheckCircle2` in `GOOD`, `AlertTriangle` in `BAD`), the message in `SMALL`, and an `icon_button` to dismiss it. Don't put typed signs such as ✓ or × in its text.

### Dialogs: `dialogs::Dialog`

A semibold `TITLE` with a close button, then the body, then a footer with the actions on the right: Cancel, then the primary action last. Form dialogs lay their fields out in a label column and a control column, one `CONTROL` line per field. Use the existing `Dialog` and `Field` kinds rather than building a window. The askpass window is a separate process, but it uses the same style, title, field and buttons.

## Layout

These are the alignment rules. Most visual inconsistencies come from breaking one of them:

- **One row, one height.** Controls placed side by side use the same height from `theme::size`, so that their centres line up. Don't mix a 22 px egui button with 24 px ones; raise `interact_size.y` for the row, or use the shared components.
- **Centre on the first line.** A label beside a control is centred vertically on the control's first line, not on the whole stack below it. In a form, each control sits on a line one control tall (`size::CONTROL`), as `row` in the preferences and the dialog form grid do. If a control sits above other content in a vertical layout, wrap it in a line of that height (`control_line` in the preferences) so that it doesn't rise to the top.
- **Centre text by its galley.** Place text at `rect.center().y - galley.size().y / 2.0`, or with `Align2::LEFT_CENTER`. Don't add hand-tuned pixel offsets.
- **Size checkboxes to their content.** A checkbox with an empty label takes only the box's width, so that it lines up with the left edge of the fields and buttons in the same column.
- **Let text decide widths.** Measure labels (`widgets::button_width`, `badge_width`, `layout_no_wrap`) instead of assuming English widths. When room runs out, use `widgets::fit` or `widgets::fit_path` to end the text with an ellipsis, or wrap the row.
- **Spacing separates, lines divide.** In forms and dialogs, separate groups with `space::LG` or `space::XL`, not with `ui.separator()`. A line goes only between a header or toolbar and the list under it, and between menu groups.
- **Sliders for continuous values.** Use a `Slider` or `DragValue` for a continuous amount, such as zoom, opacity or a number of lines, and keep them in pop-ups and pane toolbars. Choices use a segmented control or a combo box.

Row heights:

| Row | Height |
| --- | --- |
| List and tree rows: files, branches, remotes | 24 (`size::ROW`) |
| Graph rows | 28 (`m::GRAPH_ROW_HEIGHT`, from the layout metrics) |
| Command palette rows | 30 |
| Menu rows | 26 (`MENU_ROW`) |
| Navigation sidebar rows | 32 (`size::NAV_ROW`) |
| Two-line rows: agents, pull requests, repository cards | 40–48 |
| Panel headers and pane toolbars | 30 (`size::BAR`) |

## Exceptions

These are the only places where a value doesn't come from a token. Name the reason in a comment where you use one:

- **`menu_margin` is 6.** This matches craft-menu's own menus, so that the menu bar and the pop-ups look the same.
- **`space::CHIP` (6 × 2).** Small text sits centred in a 16 px badge with this padding.
- **Token minus 1 px.** A frame with a 1 px inside stroke may shrink its content by a token minus 1 (for example `space::XS - 1.0`), so that the content lines up with an unframed neighbour.
- **Fixed text sizes.** These keep their own sizes, written as literals next to a comment:
  - avatar initials, which scale with the picture;
  - the 10 px file-status glyph inside its 14 px mark;
  - the count under an icon in the collapsed sidebar strip (9.5);
  - the initials in the graph's small avatars (7.5);
  - the window title (13.5), the branch name in the toolbar (15) and the commit summary (15);
  - the markdown heading ramp, set relative to `BODY`;
  - the user's editor and terminal font preferences.
- **Field padding of 6 above and below a text area**, which centres its first line as in a 28 px field.

## Accessibility

- Give every custom widget a role and a label, with `widgets::clickable` or `response.widget_info(...)`, and set `selected` or `expanded` where they apply. The components above already do this.
- Keep everything reachable with the keyboard and show focus.
- Respect contrast in every theme, including the high-contrast ones, which strengthen edges and secondary text.
- Don't rely on colour alone: status uses icons and marks (✎ + −), and errors use text.

## Interface text

Every string a person reads comes from the Fluent catalogs; see [TRANSLATING.md](TRANSLATING.md). Layouts must work with text 40 % longer than English. Check with `--language pseudo`.

## Checking a change

1. Use the tokens and components above. A raw number in a painter or font call is a smell: if no token fits, add one here or list the value under [Exceptions](#exceptions). The tests check that the type table matches `theme::text`, and that no screen uses `on_hover_text`, `toggle_value` or a literal proportional font size.
2. Take screenshots in the dark and light themes, and in the high-contrast themes for anything with edges or secondary text:

   ```sh
   cargo run --locked --example ui_shot -- ./demo ./pictures --discard-edits --theme light wait:800 shot key:Ctrl+Comma wait:400 shot
   ```

   To inspect alignment closely, zoom with `key:Ctrl+Equals` before `shot`. See [TESTING.md](../TESTING.md#scripted-screenshots-without-a-display).
3. Look for:
   - rows whose controls don't share a centre line;
   - mixed control heights in one row;
   - text that is cut or overflows;
   - hover, pressed, focus or disabled states that are missing.
4. Run `cargo test --locked -p gitcraft -- --test-threads=1`. The palette tests check contrast.
