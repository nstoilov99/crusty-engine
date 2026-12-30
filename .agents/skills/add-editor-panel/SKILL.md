---
name: add-editor-panel
description: Add a dock panel to the crusty-gui editor — EditorTab variant, persisted tab id, layout profile placement, thin drawing fn, dispatch in CrustyGui::layout, View ▸ Panels entry, theme tokens + design lint. Use when adding or re-homing an editor panel.
---

What the panel should do and which editor it follows is decided in
`docs/EDITOR-UX.md` (`editor-ux` skill); this skill covers the mechanics.

Panels are thin drawing layers over state structs; logic stays in the state
module and systems. Exemplar: Anim Preview — `dock_layout.rs`,
`dock_crusty.rs`, `menu_bar_crusty.rs`, `anim_preview.rs`,
`anim_graph_preview.rs`, `anim_preview_crusty.rs`, `editor/mod.rs`,
`game_client/src/app.rs`. All editor files are under
`engine/src/engine/editor/`.

## Steps

1. **Tab variant.** Add to `EditorTab` in `dock_layout.rs`; extend
   `title_string`, `id_string`, `to_window_kind` (ordinary side panels return
   `None`).
2. **Persisted id.** `dock_crusty.rs`: `tab_id` and `parse_tab` (stable
   string — layouts on disk reference it), and a slot in the right
   `LayoutProfile` branch of `default_tree`. Side panels are not documents:
   leave `is_document` / `profile_of` alone. Persistence to
   `editor_layout_crusty.ron` (format v2, active tree + inactive profiles) is
   automatic through `CrustyDockLayout`.
3. **State** in its own module (`<panel>.rs`): durable editor state, no
   drawing. **Drawing** in `<panel>_crusty.rs`: a function taking
   `&mut Ui`, the dock `Rect` and a small context struct (see
   `graph_variables_panel` in `graph_dock_panels_crusty.rs`), exported from
   `editor/mod.rs`. It adapts state into widgets and returns actions; it does
   not reach into the world.
4. **Dispatch** the variant in `CrustyGui::layout`'s `DockArea::show_in` tab
   match in `game_client/src/app.rs`; mirror it in the floating-window match
   if the panel may float. `engine/src/engine/gui/crusty.rs` only supplies
   the root `Ui`.
5. **Menu.** `menu_bar_crusty::menu_bar_panel` — View ▸ Panels entry using
   `is_tab_open` / `open_tab`.
6. **Theme.** Colours and metrics come from `editor/theme/tokens.rs` through
   `ui.style()`; no raw hex outside the token module and no 2px edges except
   the reserved active-tab/type edge — `bash scripts/lint_design.sh` enforces
   both and runs in CI.
7. **Undo.** A panel gets the scene as a `SceneView`, which cannot be written
   to. What the user changes goes into its `Edits` (`editor/edits.rs`): `Targets`
   makes the `ChangeCommand` with a verb/object label, and
   `App::take_panel_edits` does it. Call `edits.after_drawing(ui)` at the end of
   the panel, so that a drag is one entry; a plugin's panel has that done for it.
   Commands and lasting panel state hold ids, not
   `hecs::Entity` (KNOWLEDGE.md ▸ Editing the scene).

8. **Names.** Every interactive widget needs a path a replay can click
   (`dock/<tab id>/…`; the dock adds that prefix). A widget's name is its
   label, so most need nothing. Give one a name where the label will not do:
   - No label, or only a glyph (`+`, an icon): `ui.name_next("add")` just
     before the widget.
   - A label that changes with state (`Undo Move`, `Errors 2`): `name_next`
     with a name that does not.
   - Repeated controls: put each group in `ui.named("Transform", |ui| …)`,
     or a labelled value row in `ui.named_field("Mass", |ui| …)`, where the
     value takes the row's name.
   - A region drawn by hand (`ui.interact`): `name_next` before it, and
     `ui.record(id, kind, text, rect)` after it when a script should read
     its text or state.
   - Rows of a list: name each by what it shows (the entity's name), not by
     its index, under a scope of their own (`entities/<name>`) so that a row
     cannot share a path with the panel's controls. A row with parts opens
     its scope with `ui.record_scope` and closes it with `ui.end_scope`
     (`hierarchy_crusty.rs` is the example).
     A row that is scrolled away and not drawn is still recorded:
     `name_next`, then `ui.record_hidden(id, kind, label)` with the id the
     row has when it is drawn (`hierarchy_crusty.rs`,
     `asset_browser_crusty.rs`). It gets an empty rectangle, so a script is
     told it is out of view.
   - A part of a row drawn far from the rest of it (a canvas node's pins):
     `ui.named_in(&scope, |ui| …)` around that one widget, with the scope
     from one helper (`pin_scope` in `graph_editor_crusty.rs`), not spelled
     out at each site.

## Verify

```bash
bash scripts/lint_design.sh
cargo test -p rust_engine --features editor dock_crusty
cargo check -p game_client --features editor
```

Check the names: add the panel to a test in
`game_client/tests/replay.rs`: a replay that opens it, then
`AssertNamed` and an `AssertWidget` on one of its widgets, and again after
each menu or dialog it opens. `AssertNamed` fails on a path used twice and
on `?<n>` (a widget nobody named). To look at the names, run the editor
headless with `--replay` and `--dump-ui out.json`. `docs/KNOWLEDGE.md`
▸ Replay Gotchas has the commands.

Then run the editor (`run-app` skill): open, close, re-dock and float the
panel; switch document profiles; restart and confirm placement restores.
No logger is installed — use `println!` for temporary diagnostics and remove
them before committing. Do not commit the rewritten `editor_layout_crusty.ron`
unless the default layout changed on purpose.

Done when the lint and tests pass, the dump is clean and the panel survives
a restart in the profile it was added to.
