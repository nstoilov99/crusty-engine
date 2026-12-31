# Crusty Editor — DESIGN.md

Source of truth: **Crusty Design System.dc.html** (visual mockup, kept local in
`rust-engine/docs/mockup/`) + **theme.rs / theme.json** (values, same folder;
the live copy is the engine's `editor/theme.rs`).
When adding a new menu or widget: find the nearest component on the reference page, reuse its
tokens, and if nothing fits, extend this doc first.

## Core rules

1. **Flat and opaque.** Depth comes from a lighter fill + a 1px border. No shadows, no gradients
   on base widgets. The only alpha in the system: `accent_soft` (~15%), `popover_alpha` (0.96,
   transient surfaces only), the modal scrim (0.45), and status tints (8–15%).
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
  dot in a row of the Hierarchy and an arrow back beside a value, however many there are.
- DON'T: the fill of a selected thing, menu hover, panel headers, filter chips at rest, window frame, scrollbars.

## Selection

- `selection.fill` (#3A3C42, a neutral gray) + `selection.text` (#FFFFFF), fully opaque, in every
  preset, and one small mark in the accent. The accent never fills or frames what is selected:
  - a row (list, tree, sidebar, palette): a 2px line down its left edge — `Painter::selected_row`,
    with the corners that the hover has in the same list
  - one of several labels, or a labelled button that is on: a 2px line under the label —
    `Painter::selected_segment`
  - an icon button that is on: the icon itself, no line; the line if the icon has colours of
    its own
  - an asset card: the fill of its caption, and the line at its bottom —
    `Painter::selection_line`
  - a status bar chip stands for a tab of the bottom panel while that panel is hidden, and is
    never selected: with the panel in view its own tabs say which one is in front
- Applies to: hierarchy rows, asset tiles, dropdown current value, mode-selector current mode,
  command-palette highlighted row.
- Pointer hover is always the *neutral* `hover` surface. Selected ≠ hovered — different colors,
  never combined into one.
- Multi-select: same fill on all rows; the last-clicked row adds a 1px `focus_ring` inset.
- Keyboard focus on a selected row: 1px `focus_ring` inset border, fill unchanged.
- Drag-and-drop target: 2px `accent_active` line between rows (insertion) or 1px accent border
  (drop-into). Never repaint the row fill during drag.

## State ladder (all interactive widgets)

| State    | Change                                                        |
|----------|---------------------------------------------------------------|
| default  | base fill + `stroke` border                                    |
| hover    | fill one step lighter + `stroke_strong` border                 |
| pressed  | fill one step darker                                           |
| focused  | border → `focus_ring`; nothing else changes                    |
| disabled | fill `header`, border `stroke` @ ~50%, text `text.disabled`; icons tint chrome-disabled |

One step = adjacent surface in the stack (panel → hover → active).

## Elevation

| Level | Surface        | Border          | Notes                                  |
|-------|----------------|-----------------|----------------------------------------|
| E0    | `window`       | —               | window bg, tab strips, status bar      |
| E1    | `panel`        | `stroke` 1px    | panel bodies                           |
| E2    | `header`       | `stroke` 1px    | section headers, toolbars-in-panels    |
| E3    | `elevated` × `popover_alpha` | `stroke_strong` 1px | menus, dropdowns, tooltips, palette |
| E4    | `elevated` opaque | `stroke_strong` 1px + scrim 45% | modals — always opaque      |

**On the viewport** (tools, View menu button) things float on a picture that can be any
colour. Each group is an opaque E0 surface with a `stroke` border, so that it reads the same on a
bright scene and on a dark one. The compass has no surface: its letters stand on filled ends.

While the game runs, the control of the toolbar that says what happens now has the selected look
(`Painter::selected_segment`): Play while it runs, Pause while it is paused. The viewport has a
2px line around the picture in the state's colour (`status.success`, or `status.warning` while
paused) and a small chip with the state and the keys that leave it, and the status bar names the
state. The tools that the game's input makes useless are faded, and their tooltip says how to get
them back.

Translucency is allowed ONLY at E3, is simple alpha (no blur), and is globally tunable /
disableable via `popover_alpha`.

## Status vs danger

- `status.error` colors *information*: log tags, count chips, failed progress, toast bars.
- `status.danger` colors *actions*: Remove/Delete buttons. Filled danger buttons live in confirm
  dialogs; inline destructive buttons (e.g. Remove Component) use the quiet danger-outline style.
- Count chips are filters: active = status tint fill (13%) + status border + dot; muted =
  neutral outline + gray dot. Counts stay visible either way.

## Axis fields

X/Y/Z numeric fields carry a 3px axis-colored inset edge + tinted axis letter. The axis color
never moves to the border (that would collide with focus/hover), never fills the field.
R-reset buttons are standard buttons, one per row.

## Asset tiles

- Thumbnail area never tints — selection wraps it (`selection.fill` caption + accent line at the bottom).
- 2px bottom type edge in the asset's `type_colors` entry + small mono type label.
- One tooltip, single instance, structured: name / type · size / mono path. Tooltips never stack.

## Asset reference fields

One layout for every asset-typed property (mesh, material slot, animation clip, audio, script):

- **Thumb** — 44px, `window` fill + 1px `stroke` frame, 2px bottom edge in the asset's
  `type_colors` entry. Live preview render when available, typed icon otherwise. Never tints.
- **Name dropdown** — the picker trigger. Value in text-primary; "None" in secondary;
  missing reference in `status.error` + error dot on the thumb (field chrome stays neutral).
- **Utility strip** — 18px standard buttons: eyedropper = use asset selected in browser ·
  folder = locate in browser · R = reset to None.
- **Slot chip** — read-only mono chip (`header` fill) when the mesh names the slot; same spot
  carries clip/state/bus names for animation & audio.
- Multi-slot lists: section sub-header with mono count + add-circle; elements mono-indexed.

**Picker popover** is E3 (`popover_alpha`, `stroke_strong` border): search auto-focused,
list pre-filtered to the property's type (locked type chip), current value = `selection.fill`
row, hover neutral. Current-asset actions (New / Edit / Copy / Paste / Clear) grouped below
the list; footer = mono count + key hints.

## Edit menu & settings windows

Edit menu: History (undo/redo label the verb + object, Undo History…) · Edit (clipboard) ·
Configuration (Editor Preferences… ⌘, / Keyboard Shortcuts… / Project Settings… ⇧⌘, / Plugins…).
No in-menu search — the command palette (the main toolbar's search field) is the searchable command surface.
Unavailable items disable, never hide.

One settings-window shell, two documents, told apart only by the title-bar scope chip:
- **Editor Preferences** — user-local `editor_prefs.ron`; applies live, autosaves (no OK/Apply).
- **Project Settings** — checked-in `project.ron`; dirties the project, saves with ⌘S. Its Input page is saved with it, in `content/input/default.input`.

Anatomy: 36px title bar (title + scope chip + search ⌘F) · 158px flat sidebar (categories,
current = `selection.fill`) · content = 26px E2 section bars + 28px rows (170px label column
in text-secondary, control left-aligned) · footer bar (mono file path + save state).

- Modified-from-default: `status.overridden` dot in the label gutter, label promoted to
  text-primary, mono "default …" hint, standard R reset at row end; dot accumulates on the
  sidebar category.
- Restart-required rows carry a mono warning-tint RESTART chip; footer offers "Restart now"
  while any is modified.
- Search filters rows across all categories; non-matching sidebar entries dim.
- Reset All… = quiet danger-outline in the footer; filled danger stays in the confirm dialog.
- Asset-typed settings (default scenes, …) reuse the asset reference field unchanged.
- Help text: 10px caption under the label, only where genuinely needed.

## Typography

IBM Plex Sans (UI) 18 / 14 / 12 / 10.5 · JetBrains Mono 12 for values, paths, shortcuts, logs,
counts. Mono everywhere a number can change width — it stops layout jitter.

## Iconography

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
