# Crusty Editor — DESIGN.md

Source of truth: **Crusty Design System.dc.html** (visual mockup, kept local in
`rust-engine/docs/mockup/`) + **theme.rs / theme.json** (values, same folder;
the live copy is the engine's `editor/theme.rs`).
When adding a new menu or widget: find the nearest component on the reference page, reuse its
tokens, and if nothing fits, extend this doc first.

## Core rules

1. **Flat and opaque.** Depth comes from a lighter fill + a 1px border. No shadows, no gradients
   on base widgets. The only alpha in the system: `accent_soft` (~15%), `popover_alpha` (0.96,
   transient surfaces only), the modal scrim (0.55), and status tints (8–15%).
2. **Semantic tokens only.** Components never reference raw hex or preset names. If you type a
   hex value in widget code, it's a bug.
3. **Presets swap surfaces + accents only.** `selection`, `status`, `danger`, `axis`, and
   `type_colors` are pinned across Steel / Tidepool / Graphite.

## Accent budget

Accent (`accent_active`) marks *state*, not decoration. In any one toolbar/panel view, the lit
elements should be countable on one hand — typically: the active tool, the enabled snap
toggle(s), the active tab underline. If a screen feels like it needs more accent, it needs
better layout instead.

- DO: 2px active-tab top edge, of the open document and of the panel with the focus (`stroke_strong` in the others); the mark of a selected row, segment or tool (see Selection); checked checkbox (with a tick; a dash when mixed)/toggle; slider & progress fill (a `quiet` slider, for how something is shown, has none); live profiler chips; the fill of the
  one primary button of a view (Save in a dialog); the mark of what differs from its prefab, a small
  dot at the end of a row of the Hierarchy or of the bar of a component, however many there are.
- DON'T: the fill of a selected thing, menu hover, panel headers, filter chips at rest, window frame, scrollbars.

## Keyboard focus

The control that has the keyboard has an orange ring (`Painter::focus_ring`), but only while keys
are used: after a click it would look as if the control were on. A field that is typed in shows its
border always.

## Selection

- `selection.fill` (#3A3C42, a neutral gray) + `selection.text` (#FFFFFF), fully opaque, in every
  preset, and one small mark in the accent. The accent never fills or frames what is selected:
  - a row (list, tree, sidebar, palette): a 2px line down its left edge — `Painter::selected_row`,
    with the corners that the hover has in the same list
  - one of several labels, or any button that is on, with a label or with an icon alone: a 2px
    line below it — `Painter::selected_segment`, which `Button::toggled` draws. The icon keeps
    the colour of text: it is never orange
  - an asset card: the fill of its caption, and the line at its bottom —
    `Painter::selection_line`
  - the bottom panel, folded, leaves its tabs in the status bar, on the ground of a panel and with
    the arrow that brings it back. None is selected: none is in front
- Applies to: hierarchy rows, asset tiles, dropdown current value, mode-selector current mode,
  command-palette highlighted row.
- Pointer hover of a row is `Painter::hovered_row`: weaker than the selection, without a mark, and
  never on top of one. Menu rows have the same `hover`.
- Several are selected: the same fill and mark for all, no frame. The first one, which the Inspector
  shows, has its name in the medium weight and in `selection.text`; the names of the others are as
  they are at rest.
- On a canvas (viewport, graph, curve) what is selected is yellow. Nothing else is yellow, but
  warnings.
- Selected text in a field: `Style::text_selection()`, gray too. The text keeps its colour, the
  caret and the edge of the field have the accent.
- The current value of an open list has the fill and the mark, no tick. The list opens on it:
  scrolled to it, and with the keyboard at it. One of several in a *menu* has a circle.
- A button whose menu or list is open: only the gray fill, no line, `Button::open(is_open)`.
- Keyboard focus on a selected row: 1px `focus_ring` inset border, fill unchanged.
- Drag-and-drop target: 2px `accent_active` line between rows (insertion) or 1px accent border
  (drop-into). Never repaint the row fill during drag.

## State ladder (all interactive widgets)

| State    | Change                                                        |
|----------|---------------------------------------------------------------|
| default  | base fill + `stroke` border                                    |
| hover    | fill one step lighter + `stroke_strong` border                 |
| pressed  | fill one step darker                                           |
| focused  | a field: border → `focus_ring`. A button, a box, a segment: `Painter::focus_ring`, 1.5px around the outside of its fill, so that it shows on a selected and on an orange one; nothing else changes |
| disabled | fill `header`, border `stroke` @ ~50%, text `text.disabled`; icons tint chrome-disabled |

One step = adjacent surface in the stack (panel → hover → active). `text.disabled` has at least
3.6:1 on every surface up to `hover`.

## Elevation

| Level | Surface        | Border          | Notes                                  |
|-------|----------------|-----------------|----------------------------------------|
| E0    | `window`       | —               | window bg, tab strips, status bar      |
| E1    | `panel`        | `stroke` 1px    | panel bodies                           |
| E2    | `header`       | `stroke` 1px    | section headers, toolbars-in-panels    |
| E3    | `elevated` × `popover_alpha` | `stroke_strong` 1px | menus, dropdowns, tooltips, palette |
| E4    | `elevated` opaque | `stroke_strong` 1px + scrim 55% | modals — always opaque      |

**On the viewport** (tools, View menu button) things float on a picture that can be any
colour. Each group is an opaque E0 surface with a `stroke` border, so that it reads the same on a
bright scene and on a dark one. The compass has no surface: its letters stand on filled ends.

While the game runs, the control of the toolbar that says what happens now has the selected look
(`Painter::selected_segment`): Play while it runs, Pause while it is paused. The viewport has a
2px line around the picture (`status.success`, or dashes in `text` while paused) and a small chip
with the state and the keys that leave it. Paused is a hollow ring: green runs, and yellow is
selected. The status bar names the state when no such chip is in view. The tools that the game's input makes useless are faded, and their tooltip says how to get
them back.

Translucency is allowed ONLY at E3, is simple alpha (no blur), and is globally tunable /
disableable via `popover_alpha`.

## Status vs danger

- `status.error` colors *information*: log tags, count chips, failed progress, toast bars.
- `status.danger` colors *actions*. The main button of a dialog that destroys something (Delete,
  Replace File) is white on red: `Button::danger()`. A second button that does (Discard) is neutral
  with the words in the light `danger_text` (4.5:1 or more): `Button::danger_outline()`. In a menu it
  is the last row, after a divider, with the same words: `ui.menu_item_danger(label, keys, why)`.
  In Edit it is the last of its block, with Duplicate and Rename.
- An *error* cannot be saved: it breaks something (`FieldError` of the engine). The field has the
  reason below it, its page has the icon, Save and Ctrl+S are off, and the
  footer has a link to the field ("Fix World ▸ Unload radius"): `error_link`. A *warning* is advice,
  looks the same at the field, and never stops anybody.
- Count chips are filters: one that shows its lines is on, and has the mark of a segment that is
  on; one that hides them is off, and gray. Counts stay visible either way.

## Fields

Every control is `metrics.control_height` (24) high, on `input`, with a 1px `stroke` border.

- **Number** — `DragValue`: mono digits at the left, the unit (`.unit("m")`) small and gray inside
  the right end. No steppers and no caps. `.range_line(true)` only for a real closed range (0 to 1,
  0 to 180°): gray at rest, accent under the pointer and while it is dragged, nothing at the lowest
  value. Large numbers that are only read have commas: `group_digits(12_345)`.
- **The same quantity looks the same everywhere** — the unit decides the digits, `decimals_of(unit)`:
  metres and degrees one (more if they are there), seconds three, milliseconds two. A field takes
  them by itself; for any other text there is `quantity(1.5, "s")`: `1.500 s`.
- **A range** is in the tooltip of its number by itself: "0 to 10", "At least 0".
- **X Y Z** — `.axis("X", colour)`: a 3px edge and the letter in the colour of the axis. Never on
  the border, never as a fill. The row has three equal columns everywhere, and a vector of two
  leaves the third one empty. The unit is small and gray after the label, `Position m`: the rows of
  the engine do it. In a narrow field digits after the point go first (the tooltip has them), then
  the text is 1px smaller. The letter never goes, and "Mixed" is behind it, or a dash where the word does not fit. One row says
  it in one way: where the word does not fit in one of its fields, `.mixed_dash(true)` gives all of
  them the dash (`DragValue::width_with_axis` is the room that the word needs).
- **What the game changes** — while it plays, such a value has one decimal and seconds have three,
  so that it does not jump. The tooltip has all digits.
- **One of a few** — `SegmentedControl::new(id, &labels).show(ui, rect, active)`. One Tab stop,
  Left and Right choose. If `segmented_width(ui, &labels)` is more than the room: a `ComboBox`.
- **X Y Z, only to read** — three grounds in the places of the three fields, with the letters where
  those have them, and no strips: a strip says that something can be typed.
- **Colour** — `ColorField::new(id, &mut colour).alpha(false)`: a swatch that opens the picker, and
  the hex digits, which can be typed.
- **File or folder** — `PathField` of the engine: the path and "Browse…".
- **Only to read** — `ReadSlot::new(text)`, `ReadSlot::number("0.35", "m")`: the weaker
  `Style::read_ground`, no border, no chevron, the text in `text`. `.why("…")` or a `Note` below
  says why it cannot be changed, and where it can.

## Panels of properties

The Inspector and the details of every document are one thing, `property_panel.rs` of the engine. A
document takes it through `DocumentFrame` and `section(ui, "Tracks", |ui| ..)`.

- Header: the icon on a 40px tile in the colour of the type, the name, and a small line with the
  kind: `header(ui, tile).say(ui, name, kind)`.
- The header of a document has its file: the small line is the kind and the folder, and at its end
  is the menu of the file (`FileMenu`). No section repeats that. Below it is first what can be set,
  then who uses the file, and last "About this file": what cannot be set, in read slots.
- A section that folds is a bar over the full width of the panel, 26px, `Bar::new(icon, title)`. Its
  rows begin 24px from the left, one each 28px, and end 24px before the scroll bar.
- A bar says more only where it helps: `state` is always there ("Changed"), `count` while it is
  closed ("Materials 2").
- What can be done with a row that is read, as Apply and Revert for a change of a prefab, are words
  at the end of the line that says what it is about: `quiet_button`, painted under the pointer or
  with the keys, and always there for Tab.
- In a panel as low as that of a small window three numbers are beside a label with less room, and
  not below it.
- A group in a section is `SectionTitle`: a small mono label in capitals with a line. There is no
  other heading, in the settings windows neither.
- The Details of a graph have their own headings, and their fields the same edges: `field_edges`.

## Rows of a form

`FormRow::new("Linear damping")` has the label in `text_secondary`, the field in a column that all
rows share, and 24px at the end for the way back.

- All that is in a panel ends there: also rows that have no way back, buttons under a form and
  lists of files. `.no_reset()` is only for dialogs and popups, none of whose rows has one.
- Two fields in one row: `field_pair(ui, |ui| .., |ui| ..)`, equally wide, 4px apart.
- A dialog with two fields or more has the labels at the left, too. One field alone has its label
  above it.
- Labels are sentences: "Linear damping", "UI scale". The engine makes them with `sentence(key)`.
  Names of components, panels, assets, menus and buttons are in Title Case.
- A value that is not the default has its label in `text` and the arrow back, always in sight:
  `.reset(Some("0.5"))`. In the Inspector it is dim until the pointer is in the row. No dot and no outline: dots are for tabs and pages. The way back
  to the prefab or to the parent has the same picture: the tooltip says to what. In a wide window with fields of different
  widths the arrow stands 6 px after its field: `.resets_beside()`.
- Something is wrong: `.note(Some(Note::new("This name is taken").warning().button(Some("Use the
  other"))))` gives the field the icon, the words and the button below it, and no edge: orange is
  the field that is typed in, yellow what is selected. `Note::blocking(true)` is a problem that
  prevents saving: the icon of errors, and an edge around the field. A cell or a field in a list
  has no room below: `warning_sign(ui, field)` puts the icon inside it, and the tooltip has the
  words. Alone: `Note::new(text).warning().button(Some("Fix")).show(ui)`. A second repair that
  keeps more of what was typed stands before the first: `Note::also(..)`; the row answers with
  `also_fix`, a note alone with `show_both()`.
- A number that is typed out of its range: `DragValueOutput::becomes` says what it will be. In a
  row, `ui.report_invalid_entry(why, "Use 1000")` shows that as its warning.
- A list that would cover the message below its row opens above it: `Popup::upward(true)`.

## One look for one thing

- **On, off, not usable.** On: gray fill and a 2 px orange line over the whole width. Off: no
  fill, the picture and the words in `text_secondary`. Not usable: `text_disabled`, with the reason
  as the tooltip. A count of 0 changes the number and not the look of the switch. A switch that is
  only a word, with no picture, is a checkbox with that word.
- **Dots.** Orange: not saved. Gray: differs from the prefab, or not the default. Never in a row.
- **Red.** A destructive action gets a filled red button only when the dialog asks for that
  action, as in Delete, Replace or Reset All Layouts. Beside Save, Keep or Restore, the destructive
  alternative goes at the left in quiet red text on a normal button. A dialog has at most one
  filled button. What opens a confirmation uses quiet red text too. No red outlines. When the
  action is irreversible, say "This cannot be undone."
- **Yellow** is what is selected, in a graph, a curve, a map or the 3D view. A warning is the icon and
  its words. Nothing else is yellow: not slow, not missing, not wrong.
- **What stops a save** is the error icon, the words in `text`, a red edge at the field and the words
  below it. The page in a list and the status bar have the same icon. What can still be saved has the
  warning icon and no edge. The button that mends it is under the field, in the column of the fields,
  and never in the footer. Words are never red to say that something is wrong.
- **A changed value** has the arrow back in its own 24 px at the end of the row, always in sight. An
  orange bar at the left is only what is chosen, an orange dot only what is not saved.
  While the game runs, its row also says "was 4.0", 11 px and quiet, without the unit: always on a line of its
  own right under the field, at the left edge of the field that changed (under X for X). This is the
  only place. Then only what was changed in this run has the arrow, which goes back to that value. The way to
  the default is a second row of the menu of a right-click, below "Back to 4.0".
- **Orange** is what has the keyboard, the mark of what is chosen, and what is not saved.
- **Words for what differs.** "Change" and "unsaved" are about the file. "Override" is a value that is
  not as in the prefab or the parent. A name that is not used yet: "Will be saved as".
- **Is it saved?** The title, the dots, the rows, the footer and the status bar ask the same function,
  in the frame of the edit. A value that is put back by hand is saved again.
- **A name that is taken** is one block everywhere: below the field the icon and "This name is taken",
  under it "Use lamp_1" and "Replace…". The footer has Cancel and the main button.
- **To go or to do.** What does something, or leads somewhere, and stands by itself is the normal small
  button ("Show Block 11", "Show 6 more", "Apply"): never bare gray words, which look like a label or like
  something that is off. In running text it is a link in `text` with an underline, never orange.
- **An underline** is a link, under the pointer; in running text always. What a search found has a gray ground.
- **The lower edge of a panel** never cuts through the words of a row: a row of which the words have no
  room is not drawn there at all.
- **One save.** Save in the status bar is for the document in front, and for nothing else; it is off when
  that has nothing to save. Saving all is a row of the list behind "2 unsaved" (a button of 24 px) and of File. An
  editor of a file has no Save of its own beside it. If saving does more, the button says so: "Save and
  Reimport". A settings window has Revert and Save in its footer; while it is in front the status bar
  has no Save, so that there is never a second one in sight.
- **Above or beside** is chosen by the width of a panel and never by its height.
- **A name that is too long** is cut in the middle, a path at a "/" at the front. Nothing is cut
  without "…". It has one cut and never two, gets the whole free width, and its last
  word or number is always whole. What shows at its end under the pointer or on the selected row has room of
  its own, and never lies over a letter: in a tab that room is always kept, in a row the name is cut for it.
- **The same width, the same cut.** Rows of one list that are cut all have the same room for the name, at
  rest, under the pointer and selected: a name does not change when one points at it. Names that start
  alike are cut at their start: "…0_down_1".
- **Keys in a list, tiles or a tree.** All of it is one stop for Tab, Down in its search goes into it, and
  the arrows go over what is drawn, folders too. What they reach is scrolled into sight and has the ring.
- **A part that folds** has two looks: the bar of a section, and inside one an arrow with normal words
  ("Advanced · Pressed"). Small capitals are a heading and never fold.
- **Labels** start at the left edge, fields at one second edge, and the three places behind them at a
  third, in all parts of a panel. A number is at most 160 px wide, all else at most 360.
- **A note** of one or two lines starts at the left edge of the fields, without a box. Its button is under it.
- **A choice of two or three** that are never off is a segmented control. No word that flips.
- **Sorted** is an arrow after the word of the heading.
- **Used by**, then **About this file**: the last two parts of each editor of a file.
- **Numbers.** `87%`, `0.7 s`, `×1.0`, `1.81 m`. Text is at least 11 px, the letter of an axis 10 px.
- **A bare icon** has 24 px to hit, a ground under the pointer and a tooltip.
- **An asset** is chosen in one field: a picture slot, or one row of at most 360 px with a small
  picture, the name, the list and the find icon. Behind it are three places of 24 px: eyedropper, find,
  way back, outside of the edge of the field, for a slot with a picture and for one row. One with nothing to
  do stays empty, so that they are in line from row to row. An editor of a file has no scene to pick from: there are
  two, and no eyedropper. When less than
  120 px are left for the name, the label goes above the field.
- **A file that opens** (Used by, a scene in a list) has the find icon at its end, and the underline
  under the pointer.
- **Undone** and what is like it stands at the middle of the bottom of the picture
  or the map, never over rows or buttons.
- **A row of a list** has its bin 8 px after its last field, under the pointer and on the
  selected row.
- **A pop-up** is as wide as its words. It starts at the left edge of its button; if it would leave
  the panel, the right edges meet. The current value, or what Enter takes, has the gray fill and the
  orange mark; the row under the pointer has the fill of `hover` alone. Why a row is off is its
  tooltip: the key of a command stays in its place. Checks come before actions. A menu of one row is
  a button instead, at the left under the list, and for the value of a row it is the arrow. What only names a group of rows stands at their right end.
- **A tab.** The one in front has the gray fill. The orange line on top is for the document in work,
  and for a panel while it has the keyboard. A name of up to
  160 px is never cut; the tabs without room are behind "3 more" at its right end, which lists those and no
  others. The
  tooltip has the whole name. The room of the cross is always kept, and that of the dot of an unsaved file
  beside it; the file in front always shows its cross, a panel only under the pointer. The icons of those behind are at 60 %. Its menu opens under it. The arrow that folds a dock is always there, at its right end.
- **What has no mesh** (a light, a camera, a sound, an effect, an empty entity) has a 16 px mark in the
  3D view, in `text_secondary` on a dark round ground of 24 px. Selected it is yellow, and shows
  how far it reaches as a yellow line of 1.5 px. A game that runs has neither.
- **A search field** has the magnifier and says "Search assets", without dots.
- **A picture slot** (mesh, material, character, parent) has one shape, also when it is empty or
  mixed: label above, 44 px picture, list. A map, a clip or a curve is always one row.
- **What cannot be edited** stands on `read_ground()`: `ReadSlot`. Its numbers are mono, its words are not.
  Its X Y Z are letters in `text_secondary`, without the colored strips.
- **The bar of a 3D preview** ends with "View" (only with more than the floor to choose), "Floor" and "Frame".
- **The columns of a list** stand together: the name takes what it can use, at most 480 px, and the others are
  right behind it, numbers ending at the right edge of their column. What is left is free at the right end.
- **A dialog** keeps its upper edge while it grows or shrinks. It is 400 px wide for a question, 520 for a form and
  680 for a list with columns.
- **Under the pointer** is the fill of `hover` alone, also on a card; never on what is off.
- **A tooltip** is the name with its key behind it, without brackets, then a quieter line that says more.
- **No heading** that says again what the title of the page or of the section says.
- **Words.** Entity, not object. "Frame" in 3D and "Fit" in 2D, never "Focus". "Scroll to zoom". "Open
  Folder". Color, Meters, Center, License. 49,112. Curly quotes around a name. A path has the font of
  the other fields.

## Nothing there, and what cannot be done

- A search without a result: `EmptyState::nothing_matches(&search)`; `show` returns true to clear it.
- What a search has found stands out in labels and in texts: `FormRow::mark(query)`, `Note::mark(query)`.
  The letters are white on a gray ground that shows on a selected row, too. Never orange: that is
  for what is chosen.
  Every list, tree and tile does it, with `marked_text(ui, at, text, query, size, colour)`; bold is not
  for it. What has the letters in its name comes before what has them in its explanation.
- Nothing there yet: `EmptyState::new("No sounds yet").button(Button::new("Import…"))`.
- Off for a reason: `Button::blocked(Some("Select one entity to rename it"))` and
  `ui.menu_item_blocked(label, keys, why)`. The tooltip has the reason; `None` is on.

## To add something

Two forms, both outlined and with the plus: `Button::add(ui, "Add")` in the bar of a panel, and
`Button::add(ui, "Add Track")` under its list, at the left and as wide as its words. Under 240px
the one in a bar is the plus alone.

## Tooltips

At most 320px wide. The first line of the text is the name and the key, and what comes after a line
break is quieter below it. It is never over what one goes to next, and it finds its place itself:

- anything in a `FormRow` or in a `ScrollArea`: beside the panel, at the height of its row
- the row of a menu or a list: beside that
- a button of a toolbar: under it, inside its own panel

## Previews and canvases

The status bar says what the mouse and the keys do, for the canvas under the pointer, or else the one
with the keys: a canvas calls `hints::leave_hints(ui, rect, ORBIT_HINTS)` in each frame, and has no line
of its own. Keys are caps, what is most useful comes first. What is no key has only words:
`("", "Drag a diamond to move it")`. `DocumentFrame { hints }` does it for all asset editors. A list in a
popup and the command line of the Console keep a `HintStrip` of their own.

Where a canvas has two parts, the hints are those of the part under the pointer, and so is what F
does there: "Frame" for the 3D picture, "Fit" for the timeline.

Every 3D picture stands on the same ground: `stage(ui, view, preview, joints)` paints the background and
the floor, whose squares are 0.1, 1 or 10 m wide. "Floor" turns it off for all of them: a button in the
bar (`floor_button`), or a row where there is a View menu anyway.

A playhead is a 1px line in `text`, with its value on a chip: `ValueChip`, dark mono digits on near
white, a time as `moment(seconds)`: `0.333 s`. Yellow stays for what is selected, and
the start and the end are lines in `text_secondary`. A playhead out of sight leaves its chip at that
edge, as a button that brings it back. What plays is above the picture: play, to the start, a step
back, a step forward, loop, the time.

A splitter is a quiet line. When the pointer rests on it, the line is one step lighter; it has the
accent only while it is dragged: `splitter_color`.

A click has at least 22 by 22 px to hit, also at a lock, an eye and a checkbox.

## Asset tiles

- Thumbnail area never tints — selection wraps it (`selection.fill` caption + accent line at the left, as in every list).
- 2px bottom type edge in the asset's `type_colors` entry + small mono type label.
- One tooltip, single instance, structured: name / type · size / mono path. Tooltips never stack.

## Asset reference fields

Two sizes for every asset-typed property (mesh, material slot, animation clip, sound, script):

- **Big** — a 44px picture (`window` fill, 1px `stroke` frame, 2px bottom edge in the asset's
  `type_colors` entry; an icon if there is no picture), beside it the name.
- **One line** — as high as every control, for lists and wherever there is less than 170px. The
  picture is inside the field.
- Two bare icons in `text_secondary`, with a ground under the pointer, are behind the edge of the field
  in both sizes: the eyedropper takes the asset that is selected in the browser, the other one shows it
  there. In an editor of a file there is only the second.
- They have fixed places: one with nothing to do is not drawn, and keeps its
  room. Where the name would have less than 120px the label goes above the field, which gets the
  whole width.
- The name has no folder and no ending, and is cut in the middle; the tooltip has the path. "None"
  in secondary; a missing one in `status.error`; "inherited" behind the name of one that comes from
  a parent. A field that can only be read has the ground of a `ReadSlot`.
- Names and icons of the kinds come from `AssetType` (`name_of`, `icon_of`, `plural`).

**Picker popover** is E3 (`popover_alpha`, `stroke_strong` border): search auto-focused,
list pre-filtered to the property's type (locked type chip), current value = `selection.fill`
row, hover neutral. Current-asset actions (New / Edit / Copy / Paste / Clear) grouped below
the list; footer = mono count + key hints.

## Edit menu & settings windows

Edit menu: History (undo/redo label the verb + object, Undo History…) · Edit (clipboard) ·
Configuration (Editor Preferences… ⌘, / Keyboard Shortcuts… / Plugins…). Project Settings… and Start Screen are in File.
No in-menu search — the command palette (the search field in the first row) is the searchable command surface.
Unavailable items disable, never hide.

One settings-window shell, two documents, told apart only by the title-bar scope chip:
- **Editor Preferences** — user-local `editor_prefs.ron`; applies live, autosaves (no OK/Apply).
- **Project Settings** — checked-in `project.ron`; dirties the project, saves with ⌘S. Its Input page is saved with it, in `content/input/default.input`.

Anatomy: 36px title bar (title + scope chip + search ⌘F) · 158px flat sidebar (categories,
current = `selection.fill`) · content = `SectionTitle`s + 28px rows (170px label column
in text-secondary, control left-aligned) · footer bar (mono file path + save state).
The chip is words alone, without an icon: `Window::scope("This computer")`, and only
where the title does not say it: `Project Settings` has none. The file is at the left of the
footer when nothing else is there: an error or what is unsaved comes first.

- Widths: a number is 160px wide with its unit inside, a list 240px, a path or an address has all
  the room. A choice of a few is as wide as its words need (240, 360 or 460).
- A setting that another one turns off shows its value to read, with a button that leads to that
  other one ("Show Wire Style"), and the reason below it.

- Modified-from-default: as in every form, the label in text-primary and the arrow back at the
  end of the row. The page has a dot in the sidebar.
- Restart-required rows carry a mono warning-tint RESTART chip; footer offers "Restart now"
  while any is modified.
- Search filters rows across all categories; non-matching sidebar entries dim. Rows that have the
  letters in their name come first, then those that have them only in the explanation, under the
  same heading with the note "in an explanation".
- "Reset Preferences…" is a normal button in the footer; red is only in the dialog that asks,
  whose title and button use the same verb ("Reset preferences?", "Reset Preferences").
- Asset-typed settings (default scenes, …) reuse the asset reference field unchanged.
- Help is the tooltip of the label. A line in the page only where one cannot choose without it.
- Few icons: a page of settings is words and fields. Search, close, undo, redo, the arrow back,
  chevrons, the picture in an asset slot and the sign of a warning; nothing else.
- Words: "Reset" goes back to the default, "Revert" to what is saved. The key is "Del". The root of
  the assets is "Content", never "." or an empty field: `content_folder(ui, id, &mut folder)`.

## Typography

IBM Plex Sans (UI) 18 / 14 / 12 / 10.5 · JetBrains Mono 12 for values, paths, shortcuts, logs,
counts. Use `TextEdit::mono()` for commands, including their hint and caret placement.
Mono everywhere a number can change width — it stops layout jitter.

## Iconography

Few icons. One stays only if it tells kinds apart in a list or a slot (entity, component, asset,
folder), if it is a tool or key that everybody knows and that has no room for its word, or if it
warns; everything else is a word or nothing. So no shared part needs one: `Bar::new(None, title)`,
`header(ui, None)`, and an `AssetSlot { in_window: true, .. }` of a settings window is the name
and its list alone.

The editor's icons, their palette and when they are tinted: `docs/editor-ui-style.md` in the
engine. Tile edges use `type_colors`. The logo renders in chrome as a flat single-tint glyph;
full-color crab only on splash/about.

## Do / Don't

- DO put every editable field on `input` (darkest) — the inset look needs no shadow.
- DO use mono for any value a user might compare or scrub.
- DON'T introduce a second accent hue inside one preset.
- DON'T use `selection.fill` for anything that isn't a current selection/value.
- DON'T round anything beyond `radius_panel` (6). No pills except count chips (h/2).
- DON'T add borders thicker than 1px — 2px is reserved for the active-tab edge, the mark of a
  selection and the tile type edge.
- DON'T let transient UI (tooltips/menus) own state: they render from tokens and die on dismiss.
