# Editor UX reference

Which existing editor each surface of this editor follows, and the one
pattern to copy from it. Unreal is the default reference. Godot is the
reference for scene composition and in-editor documentation, Unity for the
game UI designer and the command palette, and Blender for the start screen.

Read this before designing or changing an editor surface. Visual style
(tokens, states, spacing) is a separate matter: see
`crates/crusty-gui/docs/DESIGN.md` and the design lint
(`scripts/lint_design.sh`).

## Reference per surface

| Surface | Reference | Pattern to copy |
|---|---|---|
| Docking and layout | Unreal | A saved layout per asset-editor type; ready-made layouts and the user's own in one menu |
| Details panel (Inspector) | Unreal | Search box, collapsible categories, a reset-to-default arrow that also marks overridden values. While the game runs: live state first, then the same fields, whose changes last until it stops. A component that is closed says in its bar what it is. What the game itself made has plain text instead of greyed-out fields |
| Content browser | Unreal | Sources tree on the left, tiles with an asset-type colour strip, type-filter chips |
| Outliner (Hierarchy) | Unreal | Filterable tree with folders, visibility and lock columns, prefab-instance badges |
| Viewport and gizmos | Unreal | W / E / R modes, world/local toggle, a snapping bar inside the viewport, right-mouse fly; the tools float on the picture instead of taking a strip above it; the compass is clicked as in Unity |
| Document tabs | Unreal | One row across the window, over everything that belongs to the open document; side panels keep their own tab bars |
| Start screen | Blender, Unreal | Blender's place: a panel over the open editor at start-up, which Escape and every choice close. Unreal's content: templates for a new scene, and recent scenes and samples as cards with a picture |
| First row | Unreal | One row for the whole editor: menus, the play controls in the middle of the window, the search, the layout. Unreal has a toolbar below its menus; here the documents get that room |
| Adding an object | Godot, Unity | One place: "+ Add" in the Hierarchy, where the object appears. It lands where the camera looks and is selected |
| Play controls | Unreal | One joined group of icons, names and keys in the tooltips, a play-mode dropdown at its end, plus Eject (F8) to detach from the player while the game runs: the editor camera flies, the game gets no input |
| Prefab and scene composition | Godot | An instanced scene opens in its own tab; editable children; revert per property. Apply as in Unity, but saved with the prefab; overrides found by comparing, as in Unreal, but kept when the prefab gets the same value (ADR 0008, decision 10) |
| Data assets and tables | Unreal | A typed row struct as the schema, a row grid above the selected row's details, CSV import and export |
| Material, texture, sound and animation | Unreal | Each opens in a document tab: a preview with its tools at the left, the values at the right; notifies as flags on a timeline |
| Landscape tools | Unreal | Sculpt and Paint modes, brush size / falloff / strength, weight layers |
| Game UI designer | Unity UI Builder | Hierarchy, a WYSIWYG canvas, a style inspector, anchors |
| Graph editors | Unreal Blueprint | Dragging off a pin opens a context palette with search |
| Command palette and search | Unity Search | One fuzzy palette across commands, assets and entities; every action shows its shortcut |
| In-editor documentation | Godot | Tooltips and F1 pages generated from the doc comments of the component schema |

## How to apply it

- **Copy the pattern, not the pixels.** The table names an interaction. The
  look comes from this editor's own design system.
- **How closely to match** is set in `CLAUDE.md` ▸ Following Visual
  References; it applies to the reference's behaviour as well as its look.
  When you depart from the reference on purpose, say why in the PR.
- **One reference per surface.** If a surface needs something its reference
  lacks, take the nearest equivalent from the same engine before mixing in
  another.
- **Every mutation is undoable** and labelled with a verb and an object, in
  Edit ▸ Undo. A surface that writes the world directly is not finished.
- **Every interactive widget has a stable id** (roadmap task M11.4), so the
  verification harness can drive the surface from a script.
- **Colours and metrics come from theme tokens**, checked by
  `bash scripts/lint_design.sh`.
- **Verify with the harness:** a replay script that exercises the surface and
  a golden image of it, once the harness exists. Until then, a screenshot
  reviewed as `CLAUDE.md` ▸ Visual Changes describes.

## Where each surface stands (2026-12-31)

Only what was checked in the code is listed. Each that exists
has a golden image (`tests/visual/`), but for the question after a crash, which `game_client/tests/autosave.rs` tests. Check the current state again
when you start work on a surface.

| Surface | Verified today | Roadmap |
|---|---|---|
| Docking and layout | Per-document layout profiles exist, under one row of document tabs; Assets, Console and Profiler share a bottom panel that Ctrl+Space hides, and each keeps its own height. Beside a graph or another document it starts hidden, and "Show in Assets" brings it back. Side panels are as wide as their rows need in a window of 1200 to 1700 px. A layout menu with five ready-made layouts and the user's own | none |
| Document tabs | One row across the window for scenes, prefabs, graphs, tables, curves, blend spaces and models. A dot marks unsaved work, and closing one that has some asks first. Each has its own undo and its own layout. Save All saves prefabs before scenes | none |
| Details panel | Rows from the description of each component, a filter box, every edit is one step of undo, several objects can be edited at once, and Add Component is a list with a search. Remove Component takes along what does nothing without it, as one step of undo that names it all: with the Transform go the mesh, camera, point or spot light, body, collider, character and sound in the world. The root of an instance keeps its place, and the menu says so. What is below moves to where the next object with a Transform is. What this build does not know stays in the file. While the game runs it changes values (see Play controls); a body, a collider and, when joined to a server, everything are read-only | none |
| Content browser | Folder tree and thumbnails; without the tree the folders come first among the files. The Filter menu takes several types at once, each with a chip under the path that a click removes. In little room the tools take two rows, and a long path starts with "…". A delete, a move and a rename say which scenes and prefabs lose a prefab by it | none |
| Outliner | A tree with search, folders for what is at its top, and a lock and an eye for each row (for all rows that are selected), saved with the scene; an icon for an instance of a prefab and a mark for a change, an added object or trouble; a menu for a row (clipboard, rename, delete, add a child, unparent, move to a new folder, focus, prefab, expand), one for a folder and one where no row is (also: show all that is hidden); several rows move in one drag | none |
| Viewport and gizmos | Click to select, Ctrl+Alt and drag for a box around whole objects (Shift adds), one gizmo for all that is selected (it scales along the axes of the first object, whatever the setting for the axes is, as in Unreal), a line around what is selected (`selection.outline`, the colour of a selected graph node; paler behind other objects and around all but the primary one), tools and snapping (steps from 0.01 to 10 m, 5 to 120°, or a number of one's own), the View menu (lit, wireframe, grid, gizmos, collision), full size (F11) and a compass that turns the camera, all on the picture | none |
| Unsaved work | Copied to `.autosave/` every few minutes (a preference), never over a file. After a crash the next start lists the copies and offers Restore, which opens them as unsaved changes, Delete Copies, or Later | none |
| Start screen | Two templates, Open Scene, project settings, component help, the last eight scenes with the open one first, and three samples; also under Help. A scene's picture is the viewport when it was last saved, in `.thumbnails/` | none |
| First row | Menus, play controls, the search field, which opens the command palette, and the layout. In a narrow window the search gets shorter, and then an icon | none |
| Adding an object | "+ Add" in the Hierarchy has an empty entity, shapes, lights and prefabs, one undo step each. The command palette has the same ("Add Point Light"), also with the Hierarchy closed | none |
| Status bar | What a click on it opens, and what the mouse and the keys do in the canvas under the pointer: the 3D view, a graph, a curve, Assets, the Profiler. With the pointer elsewhere it is about the document in front | none |
| Play controls | Play, Pause, Stop, Eject (F8), "Join a Server" and "Host a Game" exist, in one joined group; the Play button and the status bar show the state. While the game runs the Inspector changes values, with an undo of their own, but not a body, a collider or the place of what has a body, and nothing while joined to a server. Stop puts all back. Then a chip on the picture says how many were changed: Keep makes them one step of undo in the scene, Show lists them, and Discard, Esc or the next Play lets them go | none |
| Prefab composition | Add places a linked instance, what is changed on it is saved as overrides, and a changed prefab file changes every open scene, one that plays after Stop. The Hierarchy and the Inspector show what is an instance and what is changed, with a way back for each change. A prefab opens in a tab of its own, from the browser or from an instance. Create Prefab makes one of an object, or a variant of an instance, and a prefab can be dragged from the browser into the picture or the Hierarchy. A change is applied to the prefab, one or all, in its tab behind the scene. It waits there until the prefab is saved, which the same button does | none |
| Data assets and tables | A grid above the details of the marked row, with sort, filter, mistakes in red, undo, and CSV out and in. Typing on a cell replaces it, Enter goes down, Tab goes on. Enter opens a list, and Space turns a checkbox. Publish to Server gives the saved abilities to the local server, and the Console says how it ended | none |
| Material, texture, sound and animation | A material or an instance on a lit sphere, cube or plane, with its own values marked; a texture with its channels and zoom; a sound with its wave; a clip on a character, with markers that are added, dragged and named on a timeline. Texture and sound have nothing to set, because no import setting of theirs exists. The header has the file: its name, its kind and folder, and a menu to show it in Assets, open its folder, copy its path, open it elsewhere or import it again. Below it is first what can be set, then who uses the file, and last what there is to know about it | none |
| Landscape tools | A button of the viewport, and Sculpt Ground in the palette, make the left mouse button a brush for the ground of a streamed world. Sculpt has Raise, Lower, Smooth and Flatten. Paint has Draw, Erase and Smooth, and a list of up to four materials: a click selects the one to paint with, Add Material or a drop from the browser adds one, and the row of the selected one is the field of its material, with the tile size below it. The first is the base, which is wherever nothing else is painted. One cannot be removed or moved in the list, but an undo takes it back. It goes on while the button is held still; Shift turns Raise and Lower round, and Draw and Erase. Two circles on the ground show the radius and where the falloff begins. The Inspector has the tools and the radius, falloff and strength, `[` and `]` change them (alone, with Alt and with Shift), and the corner of the picture says them. A drag is one step of undo, Escape takes one back that still goes on, and a second Escape leaves the mode, as selecting something else does. Unsaved ground can be played on, and is saved with the scene | none |
| Game UI designer | Missing; the HUD is written in code | M19 |
| Graph editors | Dragging off a pin opens the palette. A graph opens with all of it in view, down to 60 %. If it needs more room it begins at its first event at 80 %. Later it opens where it was left. Below 80 % a node is a block with its name. Comments, bends in wires and a sheet of the keys; Details with the values, problems and connections of the selected node, or with all that can be set on the chosen variable; while the game runs, a list of the objects that run the graph | Polish is parked (old Task 45.5) |
| Command palette | Ctrl+Shift+P: commands with their keys, the entities of the scene and the assets, by a few letters of each word, what was chosen last first. A command that would do nothing now is grey and says why. Enter runs, selects or opens. Open Scene and Find Entity are the same list with one kind in it | none |
| In-editor documentation | F1 with the pointer on a component or a field in the Inspector opens a window with what it is for, all its fields (what they take, their limits and default) and the field marked. The list beside it has all components. Also in the menu of a component, in Help and in the palette. F1 elsewhere closes it. While the game runs the key is for the mouse of the game | Graph nodes have only their tooltips |

To add a panel, follow the `add-editor-panel` skill.
