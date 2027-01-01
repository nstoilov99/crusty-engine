# Editor Icons

> The visual design system (tokens, state ladder, elevation, selection,
> accent budget, settings-window anatomy) lives in
> **`../crates/crusty-gui/docs/DESIGN.md`**. This file is about the icons.

Every icon is an SVG in `engine/icons`, looked up by its file name:
`icons.get("folder")`. The editor loads the whole folder at startup, so a new
icon needs only a new file. To add one, use the `add-icon` skill
(`.claude/skills/add-icon/SKILL.md`): it has the icon drawn in this style and
compared with the others.

The icons are the engine's own and drawn from scratch. Do not add icons from
an icon site or a library, and do not trace one.

## Look

Flat and simple, like the icons in Godot and Unreal: you see one and know what
it is without a label. It has to read at **16 px**; judge it there first.

- **At most two colours.** White and grey-blue do not count, and shades of one
  colour count once. One plain colour is fine. Only the gizmo icons (`move`,
  `rotation`, `scale`) have three: X red, Y green, Z blue, with Z up.
- **No** gradients, glow, shadows, transparency, text, outlines around
  everything, or decoration that says nothing.
- **Say the type or the action**, not the shape of a widget. Two icons that are
  shown side by side must differ in silhouette, not only in colour.

## Shape

- Canvas `viewBox="0 0 24 24"`, all ink inside 1–23, about 21 units across.
- Put important edges on multiples of 1.5: that is one pixel at 16 px. Leave
  1.5 units between separate parts.
- Lines 2–3 units wide with round ends. Corners 0.75–1 on small parts and
  2–2.5 on large bodies. Dots at least 3 units wide.
- Cubes are seen from above, with vertical sides; an edge that goes back rises
  0.54 for every 1 across. The top is lightest, then the left side, then the
  right.

## Palette

| Used for | Colours, light to dark |
|---|---|
| Tools, buttons, paper, supports | `#E6EFF9` `#9FB5CF` |
| Entities and bodies | `#FFB962` `#FF9137` `#FF8035` |
| Scene, prefab, camera, texture, code, Z axis, info | `#77CBFF` `#509BFF` `#5376B9` |
| Terrain, Y axis, play, success, sound | `#8BD172` `#52DA93` `#38B68A` `#28977E` |
| Folder, light, warning | `#FFC546` `#E89727` |
| Mesh | `#57DDCA` |
| Material, particle stars | `#B99AFF` `#845ADF` |
| Animation, particles, characters | `#F486BC` |
| X axis, stop, error | `#FF646F` |

The tests in `engine/src/engine/editor/icons.rs` read this table. They fail on another canvas, a
colour outside this table or too many colours.

## Drawing an icon in a panel

Use `icons::paint_icon`. It puts the icon on whole pixels; show it at 16 px in
rows and toolbars. There are these tints:

| Icon | Tint |
|---|---|
| Drawn in white and grey-blue (`add`, `search`, `snap-grid`, …) | The text colour of the control: `text_secondary`, `text` when hovered, `text_disabled` when disabled |
| Has colours of its own (`folder`, `mesh`, `move`, `play`, …) | `icons::own_colors(dimmed)`: as drawn, or faded when the thing is disabled or hidden. Show hover and selection with the background |
| The same, one in each row of a list (the Hierarchy, the command palette) | `icons::row_colors(dimmed, is_lit)`: quieter, so that the names come first, and as drawn in a row that is selected or under the pointer |

A folder in a row of buttons is gray like its neighbours: `icons::PLAIN_FOLDER`, made from
`folder-open` when the icons load. Its yellow is for lists.

The button at the end of a row (`row_layout::End` and the one of a `FormRow`: back to the
default, remove) rests in `text_secondary` and is `text` when hovered. In the Inspector the
way back to the default is dimmer, `text_disabled`, until the pointer is in the row
(`crates/crusty-gui/docs/DESIGN.md` ▸ Rows of a form). There can be one in every row, and
none of them is ever disabled: one that would do nothing is not there.

Asset types map to icons in `asset_browser_crusty::type_icon_stem`, components in
`component_looks::icon_of`. `HierarchyPanel::entity_icon_stem` picks the component that stands for an entity.

The `node-*` icons are for the canvas of a graph: the titles of its nodes, and
the fields in which a node names a clip or a graph (`graph_pickers::Pick::icon`).
They are drawn in white and grey-blue. A title gives them the tint of the node's
category, a field `text_secondary`;
`graph_node_look::node_icon` says which node wears which.

`logo.png` is the engine's logo and not part of the set.
