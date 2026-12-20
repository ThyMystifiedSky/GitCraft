# GitCraft design language

This guide describes how GitCraft's interface looks and how to build new screens and components that match it. GitCraft draws its own interface with egui, so nothing comes from the operating system's toolkit. The goal is that GitCraft feels at home next to current macOS and Windows 11 apps: calm neutral surfaces, one accent colour, soft rounded controls, clear focus, and content that lines up.

The tokens live in [theme.rs](../crates/gitcraft/src/app/theme.rs) and the shared components in [widgets.rs](../crates/gitcraft/src/app/widgets.rs). Use them instead of writing numbers and painters again. If a screen needs something the components don't offer, extend the component and update this guide in the same change.

## Principles

1. **Content first.** Repository data such as the graph, diffs and files is the subject. Chrome is quiet: neutral surfaces, thin edges and no decoration that doesn't tell the user something.
2. **One accent.** Blue marks what is selected, focused or the main action. Green, red, amber and purple keep their meanings: success or added, danger or removed, modified or warning, and AI. Never use colour as the only signal: pair it with an icon, a mark or text.
3. **Everything lines up.** Controls in a row share a height and a centre line. Labels are centred on the first line of the control they describe. Edges follow the 4 px grid.
4. **Same thing, same look.** A segmented control, a checkbox or a text field looks and behaves the same in every panel, dialog and preference page.
5. **Every theme, every language.** Check each change in the dark, light and high-contrast themes and with long translations (`--language pseudo`). Text must never be cut without an ellipsis or overflow its control.

## Colour

Take colours from the palette, `theme::p()`, never as raw hex values in a screen. The palette is a set of layered neutral surfaces, darkest at the back in dark themes and lightest at the back in light themes:

| Token | Use |
| --- | --- |
| `app` | The window canvas: the graph, editors and the preference page. |
| `panel`, `panel2` | Side panels, dialogs and cards on the canvas, and a second layer inside them. |
| `toolbar`, `tabs`, `titlebar`, `menubar` | The window chrome around the content. |
| `field` | Inside text fields, text areas and unchecked checkboxes. |
| `menu_bg` | Menus and the command palette, raised above panels. |
| `line`, `line2` | Separators, and edges that need to read more strongly. |
| `fg`, `fg2`, `fg3` | Body text, secondary text such as help and captions, and placeholder or disabled text. |
| `selrow`, `hoverrow` | Selected and hovered rows. |
| `link` | Text that opens something. |

`p().white(a)` and `p().black(a)` are the theme's ink and shade at an opacity. Ink is white in dark themes and near-black in light ones, so `c.white(0.08)` is a faint fill in every theme. Because of that, **`c.white(1.0)` is not white in a light theme**. On a solid accent or colour fill use `Color32::WHITE`.

| Constant | Use |
| --- | --- |
| `ACCENT` | Focus rings, the edge of a focused field, selection outlines, small marks. |
| `ACCENT_FILL`, `ACCENT_FILL_HOVER` | Solid fills under white text: primary buttons, checked checkboxes, the selected command. They keep at least 4.5:1 contrast with white, which a test checks. |
| `GOOD`, `BAD`, `WARN`, `AI` and `widgets::MODIFIED`, `widgets::REMOVED` | Status. Use them as a tint (`gamma_multiply(0.15–0.3)`) with an edge or text in the full colour, not as large solid areas. |

Text must reach 4.5:1 against its background, and body text 7:1 against the panels; `every_theme_keeps_text_readable_on_its_panels` checks the palette. Non-text marks such as edges and focus rings must reach 3:1.

## Typography

GitCraft uses the bundled proportional and monospace fonts from [fonts.rs](../crates/gitcraft/src/app/fonts.rs).

| Role | Size | Weight |
| --- | --- | --- |
| Page title (a preference section) | 18 | Semibold |
| Dialog title | 14 | Semibold |
| Body, controls, rows, collapsible section headers | 13 | Regular (headers in `white(0.9)`) |
| Compact controls (24 px) | 12–12.5 | Regular |
| Help, captions, secondary details | 11.5–12 | Regular, `fg2` or `fg3` |
| Code, SHAs, paths that need columns, shortcuts | 12 | Monospace |

Use monospace only for text that is code or Git data. Labels, statuses such as "Unstaged" and button text are proportional. Use sentence or title case as the English catalog already does, and don't upper-case text in code: translations decide their own case. Emphasise with weight (`fonts::semibold`) or colour, not with size jumps of less than 2 px.

## Spacing and layout

Use the `theme::space` steps, all on a 4 px grid:

| Token | Value | Use |
| --- | --- | --- |
| `XS` | 4 | Between an icon and its label, inside tight groups. |
| `SM` | 8 | Between a control and its label, and between controls in a row. |
| `MD` | 12 | Inside cards and pop-ups. |
| `LG` | 16 | Between groups, and around dialog content. |
| `XL` | 24 | Between sections of a page. |

**Alignment rules.** Most visual inconsistencies come from breaking these:

- **One row, one height.** Controls placed side by side use the same height from `theme::size`, so their centres line up. Don't mix a 22 px button with 24 px ones.
- **Centre on the first line.** A label beside a control is centred vertically on the control's first line, not on the whole stack below it. In a form, each control sits on a line one control tall (`size::CONTROL`), as `row` in the preferences and the dialog form grid do. If a control is stacked above other content in a vertical layout, wrap it in a line of that height (`control_line` in the preferences) so it doesn't rise to the top.
- **Centre text by its galley.** Place text at `rect.center().y - galley.size().y / 2.0`, or with `Align2::LEFT_CENTER`. Never add hand-tuned pixel offsets.
- **Size checkboxes to their content.** A checkbox with an empty label takes only the box's width, so it lines up with the left edge of fields and buttons in the same column.
- **Let text decide widths.** Measure labels (`widgets::button_width`, `layout_no_wrap`) instead of assuming English widths. When room runs out, use `widgets::fit` or `widgets::fit_path` to end text with an ellipsis, or wrap the row.

## Shape

Use one radius per kind of element from `theme::radius`, larger for larger surfaces, as both macOS and Windows 11 do:

| Token | Value | Use |
| --- | --- | --- |
| `XS` | 3 | Marks inside a row: file status marks, counters, progress bars. |
| `SM` | 4 | Parts of a control: checkboxes, chips, branch labels, the thumb of a segmented control, icon-button hover. |
| `MD` | 6 | Controls: buttons, fields, combo boxes, segmented controls, tooltips, selected sidebar rows. |
| `LG` | 8 | Raised surfaces: menus, pop-ups, combo lists, cards, the command palette. |
| `XL` | 10 | Dialogs and other window-sized surfaces. |

Full-width structural areas such as panels, toolbars and table rows stay square.

## Elevation

Surfaces are separated by tone and a 1 px edge first, and by shadow only when they float:

- **Flat:** panels, toolbars and cards. A tone step from what is behind them, with an optional `line` edge and no shadow.
- **Raised:** menus, pop-ups, combo lists and tooltips. `popup_shadow`, which is soft and offset downwards.
- **Overlay:** dialogs. `window_shadow` and an `XL` radius, over a dimmed window.

Don't stack shadows or draw them inside panels.

## Sizes

| Token | Value | Use |
| --- | --- | --- |
| `size::CONTROL_SM` | 24 | Compact controls: panel headers, pane toolbars, list-row actions. |
| `size::CONTROL` | 28 | Forms: preferences, dialogs, setup screens. |
| `size::CONTROL_LG` | 32 | The main action at the bottom of a panel or dialog. |
| `size::CHECK` | 16 | Checkbox boxes and radio circles. |
| `size::ICON` | 14 | Icons beside text; 16 for icons that stand alone. |

egui's own widgets (labels, `selectable_label`, combo boxes) keep a 22 px `interact_size.y` so dense panels keep their rows. Where a row mixes them with GitCraft's controls, raise it for that row with `ui.spacing_mut().interact_size.y = size::CONTROL_SM` (or `size::CONTROL` in a form, as the preferences and dialogs do).

Rows in lists are 24 px, or 30 px in the command palette, and rows in navigation sidebars are 32 px. A pointer target must be at least 20 × 20 px, so pad small icons with `widgets::icon_button`.

## Components

Use these from `widgets.rs`. Each one paints its states (rest, hover, pressed, focused, disabled) and reports its role to screen readers, so a hand-painted copy will drift.

### Buttons: `widgets::button`, `button_labeled`, `small`

Pick a `Kind` by meaning:

- **Default:** a neutral raised fill with a faint edge, for most actions.
- **Primary:** a solid accent fill with white text, for the one main action of a dialog or form, such as Clone, Create Branch or Save. Use at most one per view.
- **Success** and **Ai:** tinted with a coloured edge, for the main action of the commit panel and AI actions.
- **Danger:** a red tint with red text, for destructive actions. Confirm them in a dialog.

Pass a height from `theme::size`. Disabled buttons fade to 40 % and ignore the pointer. Put an icon before the text, not after. Icon-only actions use `widgets::icon_button` with a tooltip, which is also their accessible name.

### Checkbox: `widgets::checkbox`

A 16 px rounded box. Unchecked, it is an outlined field; checked, it is an `ACCENT_FILL` square with a white tick. The box is centred on its label's line, the whole row toggles it, and it follows `ui.is_enabled()`. Write the label as a sentence that reads correctly when checked, and put help text below it, not inside it. For a checkbox drawn inside a custom row, such as the conflict tool's line picks, paint it with `widgets::paint_check` so it matches. Don't use `ui.checkbox`.

### Text fields: `widgets::field` and `widgets::paint_field_frame`

The field colour, an `MD` radius, an edge that brightens under the pointer, and an `ACCENT` edge with a soft outer ring while focused. Placeholder text is `fg3` and tells the user what to type, not what the field is called. Custom fields, such as a search box with an icon, paint their frame with `paint_field_frame` and put the `TextEdit` inside with `Frame::NONE`.

### Combo boxes: `widgets::combo`

egui's combo box with GitCraft's chevron. It takes its height from `interact_size.y`, which forms raise to `size::CONTROL`, so it lines up with fields beside it. Don't use `egui::ComboBox` directly.

### Segmented control: `widgets::segmented`

Two to five mutually exclusive views, such as File View or Diff View, Path or Tree, and List or Agents. It is a recessed track with the chosen segment raised on a thumb. Pass a width to spread the segments evenly, or `None` to size them to their labels. Use it instead of `selectable_label` rows or hand-painted halves.

### Toggle chip: `widgets::toggle_chip`

An option that stays on, such as Inline Blame or Outline. It looks like a Default button and turns accent-tinted while on. Use it in toolbars instead of `toggle_value`. Use a checkbox when the setting is part of a form.

### Rows and navigation: `widgets::nav_row_bg`, `widgets::sidebar_row_bg`

- **Navigation sidebars**, such as the preference sections, use `nav_row_bg`: an inset rounded highlight with a short accent bar on the selected row, as in Windows 11 navigation.
- **Sidebar trees**, such as branches, remotes and worktrees, use `sidebar_row_bg`: the same inset highlight without the bar, as in macOS sidebars.
- **Table-like lists**, such as the graph, file lists and diff lines, keep full-width square rows so columns and lines stay continuous.

### Section headers: `widgets::section_head`

A collapsible header with a chevron, title and optional trailing actions. Actions are `small` buttons at `CONTROL_SM`. Check the room with `section_head_fits` and drop to an icon or a menu when the title would be cut.

### Menus, pop-ups and tooltips

Menus come from craft-menu and pop-ups and combo lists from `egui::Popup`. All of them float on the raised `menu_bg` surface with an `LG` radius, a `line2` edge and the raised shadow from the global style. Their rows are styled in one place, `MenuRows` in `theme.rs`, which applies to every egui button inside a pop-up menu but not to the menu bar:

- Rows are `theme::MENU_ROW` (26 px) tall with 8 px of room on each side, and their highlight has an `SM` radius and no border.
- The row under the pointer gets a neutral fill (`white(0.09)`); the current choice in a combo list gets a soft accent tint (`ACCENT` at 20 %, 30 % under the pointer) with normal text, not an outline.
- Shortcuts stay right-aligned in the secondary colour, groups are divided by separators, and a destructive item keeps its red text.

Build menus with `ctxmenu::item` and craft-menu entries, and combo lists with `selectable_value`, so they get these rows; don't paint menu rows by hand. **Check marks.** A choice that is on, such as a shown column, the chosen agent, the checked-out branch or the current zoom, gets an accent check icon in a 16 px column at the start of the row, as on macOS and Windows 11. Every row of that menu keeps the column so labels line up. Never type a `✓` into a label:

- In right-click and pop-up menus built with `ctxmenu`, use `ctxmenu::check(label, on, run)`. It draws the tick and tells screen readers the row is a check item.
- In a hand-built menu, use `widgets::menu_row`, `widgets::menu_heading` over a group, and `widgets::menu_width` to size the pop-up. Give a row one leading column: an icon, or a tick with `column: true` when the menu is a list of choices without icons, such as the zoom menu. Don't put a tick column beside an icon column. When the rows already have icons, mark the current choice with a badge after its label instead, as the profile menu does with `widgets::menu_row_tagged` and "In Use": a 16 px pill on an accent tint with a faint accent edge and small semibold accent text (the darker `ACCENT_FILL` in light themes, for contrast).
- The menu bar (craft-menu) only draws text, so `menu.rs` keeps one leading column free in every row and paints into it after the menus are drawn: the accent check icon on a check item that is on (craft-menu's mark is a space that only tells the row apart), and an icon on each File, Edit and Help item. View's check items share the column, so the menus have a single column, not a tick column and an icon column. When you add an item to File, Edit or Help, give its command an icon in `item_icon`; a test fails until you do.

Tooltips use `.tip(text)` from `widgets::Tip`, never `on_hover_text`. Keep them to one sentence, and name the shortcut when there is one.

### Dialogs: `dialogs::Dialog`

A semibold title with a close button, the body, then the footer with the actions on the right: Cancel, then the primary action last. Form dialogs lay their fields out on a label column and a control column, one control line per field. Use the existing `Dialog` and `Field` kinds rather than building a window.

## States and interaction

- **Hover:** brighten the fill or edge one step (about +0.04 ink opacity) and keep the text colour. Show the pointing hand only on links.
- **Pressed:** step the fill back down.
- **Focus:** keyboard focus shows a 2 px `ACCENT` ring outside the control (`widgets::focus_ring`). Every custom clickable must show it.
- **Disabled:** 40 % opacity. The control doesn't react to the pointer and reports itself as disabled.
- **Selected:** `selrow` for rows, the raised thumb for segments, `ACCENT_FILL` for checks.
- **Motion:** none beyond egui's defaults. State changes are immediate.

## Accessibility

- Give every custom widget a role and label with `response.widget_info(...)`, and set `selected` or `expanded` where they apply. The components above already do this.
- Keep everything reachable with the keyboard and show focus.
- Respect contrast in every theme, including the high-contrast ones, which strengthen edges and secondary text.
- Don't rely on colour alone: status uses icons and marks (✎ + −), and errors use text.

## Interface text

Every string a person reads comes from the Fluent catalogs. See [TRANSLATING.md](TRANSLATING.md). Layouts must work with text 40 % longer than English. Check with `--language pseudo`.

## Checking a change

1. Use the tokens and components above. A raw number in a painter call is a smell: if no token fits, add one here.
2. Take screenshots in the dark and light themes:

   ```sh
   cargo run --locked --example ui_shot -- ./demo ./pictures --discard-edits --theme light wait:800 shot key:Ctrl+Comma wait:400 shot
   ```

   Zoom with `key:Ctrl+Equals` before `shot` to inspect alignment closely. See [TESTING.md](../TESTING.md#scripted-screenshots-without-a-display).
3. Look for rows whose controls don't share a centre line, mixed control heights in one row, text that is cut or overflows, and hover or focus states that are missing.
4. Run `cargo test --locked -p gitcraft -- --test-threads=1`. The palette tests check contrast.
