# Crusty Editor — DESIGN-nodegraph.md · v1.2

One graph editor for every graph type (script, material, animation) — the node library filters by
graph type, the chrome is learned once. Reference: **Crusty Node Graph.dc.html**.
Core rules, ramp + palette maps, tokens: **DESIGN.md**.

**Status legend — spec vs build.** This document has outrun the implementation; trust requires
saying which is which. ✅ = built (in `graph_editor_crusty.rs` and/or proven in the reference
prototype's live router) · 📐 = specified only, not built. As of v1.2.2:
✅ node anatomy/edges/tags, pins + strict typing, wire colors, selection, groups/comments
(rendering), validation model, realms, break gestures, inspector, router geometry (all three
modes, continuous degradation, node-aware backward lane, Manhattan stagger — prototype-proven
against the acceptance tests).
📐 bundling proper, crossings, flow bubbles, zoom LOD ladder, copy/paste, auto-layout, per-node
previews, error navigation, find-in-graph, pin hover docs, culling budget, diff-friendly
serialization, the Editor Preferences ▸ Graph surface, debug sidecar persistence.
A 📐 item moves to ✅ only when its acceptance criteria are exercised against the Rust
implementation — the next real information comes from there, not from another spec pass.

- **Canvas** is `window` with one even field of dots: 2 px wide, 20 units apart, 12% white
  (`grid_dot`). Zoomed out, every second row and column goes, so dots stay at least 13 px apart.
  Arrow keys move a node by one dot. The grid never uses accent.
- **Node** (`graph_node_look.rs`) = a body that fades from `elevated` to `panel`, a soft shadow and
  a hairline of 5% white (`NODE_EDGE`), radius 8, 29px title, 24px rows. Min width 128, max 320
  (titles middle-truncate). The title is almost black (`input`); the category shows in three
  places: its deep tone fades out over the first 64 units, a 2px line in its line tone runs under
  the title, and its **icon** has the icon tone. No role tags: the icon says what a node is. The
  only tag left is `#1`, `#2`, the applied order of IK Chains and Play-Once Slots.
  Text on nodes is IBM Plex Sans **Medium** (`set_heavier`): small regular text gets thin there.
- **Categories** = the `categories` map, a slot of `node_tones()` (`line`, `deep`, `icon`, the
  same lightness for all twelve): Event=ember · Flow=violet · Math=azure · Logic=green ·
  Data=Text=teal · Audio=cyan · Physics=azure · Spatial=blue · Render=Gameplay=magenta ·
  Interface=Animation=rose · **Dev=neutral** · anything unreserved hashes `% 12` (`node_tone()`).
  Scripts keep out of amber to lime: dark, that part of the ramp is brown and olive, and looks
  dirty. The hash never lands on neutral, so gray always means unknown/fixture. The arrows of a
  state machine are neutral too: they are flow, as exec is, and orange there means "active".
  `Dev` is the `dev_nodes.rs` fixture category — test scaffolding, not a shipping taxonomy entry,
  and it must never be offered as a category for new work; on neutral, fixture nodes visually
  announce themselves as not-a-real-category. A fixture node MAY appear in a demo or doc graph,
  but only disclosed: the inspector prints its source (`dev_nodes.rs`) where a non-registry node
  prints `proposed descriptor`. Registry facts (type_id, category, realm) must be reproduced
  verbatim or not at all — a plausible-looking invented descriptor is worse than an admitted
  proposal. This binds docs too: a category card with no registered member gets a placeholder
  name marked SHAPE ONLY, and only `test_event` / `test_damage` / `test_add` /
  `test_editor_note` may ever be shown as real. Tags are derived per node and need not match a
  card's edge color — color answers "which category", the tag answers "what kind of node".
  Per-node color override picks from the 12 swatches and replaces all three tones — needs `NodeInst.tint: Option<u8>` (a ramp index, not a hex), `serde(default)`.
- **Pins** mirror `PinType` exactly — the `pins` map, bright tone: Exec=white@92% · Float=green ·
  Vec2/3/4=blue · Color=violet · Bool=ember · Enum=rose · Texture=amber · Mesh=magenta ·
  Entity=azure · `Domain(k)`=its registry key, else `hash(k) % 12` · **unregistered=neutral**
  (never a guessed color). Mesh/magenta is shared with the geometry *asset* on purpose — same
  concept, same row in an asset reference field; they move together. There is no Int, String,
  Quat, Transform, Struct or Wildcard — the UI must not imply one.
  Shape (`PinShape`, one meaning each; add none without a new kind of value): an arrow for exec,
  a circle for a number, a color or a list, a square for yes/no and triggers, a capsule for text
  and names out of a list, a diamond for a position or another vector, a D for a thing (entity,
  mesh, texture), a hexagon for a pose. Filled = connected, hollow = open. **Shape is deliberate
  redundancy for color-vision deficiency**: twelve ramp hues are more than some users can tell
  apart, and shape + label carry the difference. While a wire is pulled, pins that take it grow
  and glow, and everything else goes under a veil. No multi-input shape exists —
  `InputMultiplyConnected` is an error, so an input takes one edge and a second drop *replaces* it.
  Pins sit fully inside the node border (Unreal-style), 16px in; the wire terminates at the border
  at row-center. Never straddle the border: it forces overflow:visible nodes and clips against
  rounded corners. Unconnected inputs stay Blender-style — hollow socket + inline value widget.
  Drawn on a 13px square, hit-test r=9 / 18px across.
- **Typing is strict.** `validate_doc` compares `PinType` by equality; no implicit conversion exists.
  A refused drop names both types and offers a registry converter node if one exists — never a buzz.
- **Fields** (`Style::slot_fields`): a dark slot without a border, the value at the left, a small
  sign at the right that says how to change it (`‹ ›` drag, `⌄` list). All fields of a node start
  at one x and are as wide as each other. Bool is a checkbox, never a switch. A vector has one
  part per axis with the axis color at its left edge. `Raw` = a warning-dashed `preserved` chip,
  never an empty field (it is forward-compat data, not a blank). Entity pins take a wire and show
  no field.
  - **Never typed by hand** what the project knows (`graph_pickers.rs`): clips, blend spaces,
    curves, graphs, prefabs and bones come from a list with a search, and the field wears the
    icon of its kind. Bones are those of the graph's own skeleton, in the order of the tree; a
    ticked bone stands for all under it. An IK limb is chosen by its last bone; where it starts
    and bends comes along, past the twist bones of the rig, and Details can change both.
  - **A value nobody touched is grey**, a changed one white. Under the pointer a changed one has
    an orange arrow that takes it back to what a new node has.
  - **Units.** To the engine every decimal is a plain `Float`, so a time and a speed have one color
    and fit into each other. The name of the input says which one it wants, and the unit is
    written in grey behind the value (`field_unit`: s, ×, °).
  - Settings that are chosen once and left alone are in Details only (`only_in_details`).
- **Edges are keyed by pin slug**, so pin *index* must never surface in tooltips or error text, and
  reordering a descriptor's pins is a safe non-migrating change.
- **Wires** take their pin's color at 80%, 1.9px; exec wires are white at 92%, 2.4px (thickness is
  a theme metric — never a routing preference). Resolve through `wire_color()`. Hover →
  `focus_ring` + midpoint handle; a *selected* wire takes `selection.outline`. In-flight = dashed
  in the source color. Muted branch = grey fine dots. Broken = `status.error` with an × at
  midpoint. Executing = **flow bubbles** (v1.2 — replaces marching white dashes, decided; dashes
  stay spent on in-flight and muted only). Spline tangent
  `clamp(|dx|·(0.35+curve·0.55), 34, 190)`, grown when the target is left of the source; routing
  modes below.
- **Wire routing (v1.2, router corrected v1.2.1).** Three per-user modes in `WirePrefs`
  (`editor/graph_prefs.rs` — NOT `Theme`: no color, author taste, must not swap with presets;
  every field `serde(default)`; serialized as the `graph.wires` section of `editor_prefs.ron` —
  one settings file, one save path, never a second `graph_prefs.ron`):
  **Spline** (default, unchanged — do not retune the tangent), **Manhattan** (H/V, 90° corners
  rounded by `corner_radius`), **Subway** (horizontal runs + 45° diagonals, chamfered — the
  preferred orthogonal mode). The old 3-segment H/V/H angled mode is removed. Reference
  behaviour: Electronic Nodes (Unreal) — reimplement from this spec, never port the plugin's
  code (paid product; orthogonal routing itself is generic PCB/transit technique). Upsides
  beyond looks: polyline + pre-baked corner arcs tessellate cheaper than beziers, and
  hit-test/intersection become exact.
  - **The turn is anchored to a node, not to the span.** All wires sharing the anchored node
    turn at the same x regardless of span — under the Target default, every wire *arriving* at
    a node; under Source, every wire *leaving* one. This is what keeps bundles parallel and
    makes the graph read as a circuit board. The v1.2 `align` lerp (midpoint turn) is removed:
    it made the turn a function of span length, so diagonals floated marooned mid-canvas and
    parallel wires fanned apart.
  - **Geometry, `turn_anchor = Target` (default — the reference's "Right"; supersedes the
    correction brief's ship-Source note, decided against the reference screenshots).** One long
    horizontal run at the source row, then a single turn — 45° diagonal (Subway) or vertical
    (Manhattan) covering the full `dy` — ending exactly `horizontal_offset` (16, fixed,
    span-independent — replaces `stub` and `align` outright) before the target pin, measured
    from the node *border* (pins sit 6px inside). `Source` is the mirror (turn 16px after the
    source) — Target suits many-converge-on-one, Source one-fans-to-many.
  - **Near-horizontal shortcut** requires being near-horizontal: `|dy| < 2r` **and**
    `dx ≥ 6·|dy|` (~10° cap). Gating on dy alone let two side-by-side, slightly offset nodes —
    an extremely common arrangement — draw an arbitrary-angle line (dx=25, dy=19 → 37°); below
    the cap the normal path handles it on-grid (ho=3, [0°, 45°, 0°]).
  - **Space + degradation (v1.2.2 — measured, see router test report).** Subway's full-comfort
    requirement is `|dx| ≥ 16 + |dy| + 16` — one 22px row = **54px**; Manhattan needs 32px.
    When tighter, **Subway degrades continuously inside its own style**: offsets compress
    16 → 0 — at zero the route is a pure pin-to-pin 45°, still on-grid — and when `|dy| > |dx|`
    (no 45° exists) it routes **vertical-then-45°** rather than an arbitrary-angle line. The
    handoff must be continuous: the v1.2.1 compress-to-4-then-Line rule popped from a
    three-segment 45° to a 38° line mid-drag. **`min_dist` and `min_dist_style` are deleted (v1.2.3)** — dead config: continuous
    degradation plus vertical-then-45° covers every `dx ≥ 0`, the backward lane owns
    `dx ≤ −backward_lane_threshold`, and the leftward band between them routes
    vertical-then-45° (Subway) or vertical-then-horizontal (Manhattan). No input can reach a
    floor, and a documented preference nothing can trigger must not ship. The one residual —
    `|dx| < 24` **and** `|dy| < 20`, a stub between nearly-overlapping pins — draws straight
    (worst case 22° over ≤18px), which is the right answer at that size. The only mode swap is
    the L2 zoom collapse. `|dy| < 2×corner_radius` → straight horizontal. No transition may
    flicker while a node drags through a threshold. `corner_radius` 10 (reference default; was
    8), clamped per corner to half the shorter adjacent segment.
  - **Turn priority** `None` (default) | `Node` | `Pin`. None turns at exactly the offset —
    cheapest, and the only one that preserves span-independence; Node nudges to a lane clearing
    both bounding boxes (broadphase query); Pin aligns to pin positions. Node/Pin reintroduce
    per-wire variation and are opt-in.
  - **Exec override** (`exec_overwrite: Option<ExecWirePrefs>`, default off): when enabled, exec
    wires route with their own style/anchor/priority (suggested Manhattan · Target · Node) —
    control flow separated from data flow by *shape*, matching exec's existing color/width/pin
    distinctions.
  - **Smaller reference behaviours:** `disable_pin_offset` (hard turn at the border) · the turn
    offset is computed in **graph space and then scaled**, never applied in screen space — a
    screen-space 16px changes the route's shape as the user zooms and reads as a bug.
  - **Backward route**: 5 segments via a clear lane computed from **both nodes' bounding
    rects** — `min(tops) − 24` above / `max(bottoms) + 24` below, never from the pin (a pin-
    relative lane lands inside a tall node's own body and the wire runs under its own node);
    side = fewer intersected node rects in the corridor, tie → nearer the source row. This is
    the one place the router genuinely needs the broadphase. The lane engages below
    `backward_lane_threshold` (**−24**, a named `WirePrefs` field, not a magic number) — the
    band `−24 < dx < 0` instead routes vertical-then-45°/vertical-then-horizontal, on-grid.
  - **Bundling — mandatory for Manhattan, not optional polish.** Target-anchored Manhattan
    verticals coincide *exactly* at `x₂ − horizontal_offset` (six wires into one node render as
    a single thick bus; sources at different x change nothing, and Subway escapes only because
    its diagonal staggers by dy — a property of the diagonal, not the anchoring). Bundling
    ships with Manhattan or Manhattan does not ship. Shared-lane **mid-segments** offset perpendicular by `bundle_offset` 4px
    (`bundle_merge_offset` 20 where ribbons join), ordered by target Y so a bundle never
    self-crosses. Fan-out rule unchanged — both ends stay exactly on their pins. `Force
    Outside` option; above `bundle_max` 8, draw coincident. Bundling only yields parallel
    ribbons once turns are span-independent — re-check it after the router correction lands.
  - **Subway rendering details.** Bundle offsets are perpendicular to the segment (4px on a
    diagonal = 2.83px in x and y). Crossing symbols rotate to the segment angle. Below L2,
    Subway collapses to Manhattan/straight — 1px diagonals alias.
  - **Crossings.** Lower-priority wire interrupted: None (default) · Gap ~6px · Arc r=4 · Circle.
    Exec passes over data; ties → lower edge id under (stable across frames/reloads).
    Uniform-grid broadphase, hard cap ~2,000 visible segments, disabled below L2.
  - **Flow bubbles** (the one motion signal — dashes retired from execution): 4px, exec bubbles
    larger than data, 150 px/s, 40px spacing, adjustable; exec wires only by default; **only
    during an active debug session** (never on an idle graph); only above 50% zoom (L0–L1);
    optional selected-nodes filter.
  - **Acceptance tests** (each maps to a visible failure of the v1.2 router): 1 parallelism —
    two wires arriving at adjacent pins of one node, from sources at different distances, turn
    at the same x · 2 long span = one long run + a short angle at its destination, no
    mid-canvas diagonal · 3 one row apart at 60px = clean
    45° with both offsets compressed · 4 `|dy| > |dx|`, including the leftward band `−24 < dx < 0` =
    on-grid vertical-then-45°, never an arbitrary-angle kink (exhaustive sweep: every segment
    on a 45° multiple across dx ∈ [−40, 400] × dy ∈ [−200, 200]) · 5 degradation is continuous through every threshold —
    no shape pop at any dx during a drag · 6 near-horizontal = straight, no micro-kink · 7 backward =
    lane route, never through the source · 8 zoom invariance — same shape at 40% and 200% · 9
    six wires to a column of six = evenly spaced parallel ribbon (re-test once real bundling
    exists — in the un-bundled router the spacing falls out of the diagonal geometry) · **10**
    six Manhattan wires into six adjacent pins of one node = six *distinguishable* verticals
    spaced by `bundle_offset`, never one coincident bar. Tests 1, 4, 8 and 10 are the ones
    most likely to be missed.
  - **Re-verify against polylines, same release as the router:** midpoint handle and broken-× at
    the **arc-length midpoint** (not endpoint midpoint — off-wire on an L); hover = per-segment
    distance @ 9px each side (companion stroke 18 — a wire must never be harder to grab than a
    pin, whose hit radius is also 9), with a test for a wire below `min_dist`; stroke width is
    zoom-invariant (`non-scaling-stroke`) while geometry scales — this is what keeps test 8
    passing; `⌘`-drag slash-cut = exact
    segment–segment intersection, and the red-dash preview tests every segment, not bounding
    boxes; drop-on-wire splice snaps to the nearest polyline point and inherits the lane; a
    chain of three reroutes stays visually straight (each hop is its own route under the same
    rules).
  - **Settings surface:** Editor Preferences ▸ Graph (see DESIGN-panels.md — sections, disable
    rules, live preview strip, toolbar quick switch).
- **Selection is the documented exception** to `selection.fill`: a node keeps its fill and swaps
  its border to **`selection.outline`** (its own preset-invariant token — never `focus_ring`,
  which is a different JOB) — last-clicked 100%, rest of the set 55%, 2px outline offset. Accent
  on canvas is spent only on the compile chip, the marquee, and drag-time alignment guides.
- **Zoom LOD** — L0 60–220% everything · L1 55–60% inline widgets → plain values · L2 35–55% pin
  labels, values and fields drop, and the title grows into its header · L3 15–35% a bar in the color of the category · L4 <15% 4px type bars + 1px wires.
  Below 35% no glyphs are submitted at all — **except annotation titles** (group titles and
  comment NOTE bars, v1.2), which render down to L4 at a floor pixel size: on a graph too big to
  read, annotations are the only wayfinding left.
- **Say it once.** A Get or Set node names its variable in the title; the Variable row is there only
  while the variable is missing. An empty text field shows what it waits for or what empty means
  (".anim file", "Whole body"), and the row a compiler message is about gets a red outline.
- **Pins first, fields under them.** The first pin of every node is at the same height, so nodes
  in one line are joined by a straight wire, whatever fields they have.
- **Badges never stack.** One glyph in place of the title's icon, by precedence: breakpoint-hit →
  error → warning → breakpoint → hidden-pins. Status color reaches the *border* on a node when no row
  can be tinted; `status.danger` stays for the destructive action (cut wires, Delete).
- **Two annotations, not one — both tintable (v1.2).** Structure distinguishes them, so color no
  longer has to. `GroupBox` = titled *container*: tint paints the **6% body wash + 45% border**;
  20px title bar; auto-fits its nodes with a 12px margin; collapsible; below nodes.
  `CommentBox` = free-floating *note*: tint paints the **NOTE-bar fill + a 1px left edge only** —
  the body stays opaque `elevated`, never washed; 1px `stroke_strong`; 18px bar; above groups,
  below nodes; never encloses. A tinted group is a translucent region *containing* things; a
  tinted comment is an opaque card with a colored label *next to* things — distinguishable at any
  zoom, and both can now carry color.
  Tint = `Option<u8>` ramp index (12 deep-tone swatches + none), matching `NodeInst.tint`; never a
  free picker — a hand-picked color that reads on Steel vanishes on Graphite, breaks the no-hex
  lint and re-skinning; a genuine future need lands as an explicit `Custom(Color)` variant with a
  documented exception, not a loosened default. Tinted-bar label = the slot's **bright** tone —
  the `category_tag_color()` pairing, already measured AA (worst 4.89:1).
  Fields, all `serde(default)`, no migration (older files render pixel-identical):
  `CommentBox { rect, text, tint: Option<u8>, font_scale: f32 (1.0, range 0.75–3.0 — scales bar +
  body, bar height grows), anchor: Option<NodeId>, collapsed: bool }` ·
  `GroupBox { rect, title, tint: Option<u8>, collapsed: bool }`.
  Behaviour: an **anchored** note moves with the node it explains and is deleted with it
  (free-floating stays default — anchoring is what stops notes drifting stale). Corner/edge
  resize; auto-grow height to wrapped text, never auto-shrink below content; width author-set
  only. Collapse folds a comment to its NOTE bar — same `▾`, same gesture as groups.
  `#node-slug` in body text renders as a chip; click selects and frames that node (the breadcrumb
  path) — body otherwise **plain text, stored verbatim** (the `Raw` philosophy: never reformat an
  author's text on load; no markdown, no rich text, no images).
- **Validation errors** are a closed set of ten (`GraphError`), so the error UI is complete, not
  best-effort: anchor each one to the thing that is wrong (node border + gutter badge, pin ring,
  or the wire — `TypeMismatch` is the *only* error that colors a wire) and demote the corner overlay
  to a count. A click on the count lists the errors in plain words (`graph_problems.rs`); a click on
  one goes to its node. The node's tooltip and the Details panel say the same. `DanglingEdgeNode` and `SubgraphCycle` are document-level: compiler row only, the cycle
  rendered as a clickable mono breadcrumb. `UnknownPin`/`SubgraphPinUnknown` add a dashed *ghost row*
  so the wire has somewhere to land. An unregistered `Domain` pin draws neutral — never a guessed
  color. Doc errors and reference errors stay visually separate; reference errors draw on the
  subgraph node that pulled them in. Validation runs on every edit; "valid" and "compiled" are two
  chips, never one traffic light.
- **Realm / purity / determinism** are metadata, not identity: graph realm = mono chip in the graph
  toolbar; node realm = right side of the 10px subtitle row and a palette column, with `Shared`
  printing nothing; `RealmViolation` = error border + a chip naming both sides (`ServerSafe in
  Client`); non-admitted palette entries stay listed at 45% rather than hidden. `deterministic:
  false` is marked only where it matters (Server/replay), as a `~` glyph. Changing a graph's realm
  preflights the count of nodes it will invalidate.
- **Breaking connections — three paths.** Click a wire and `Del` (discoverable, no modifier; ⇧-click
  extends). `⌥`-click a pin, or a node header, to break its links (Unreal's gesture, extended to the
  whole node). `⌘`-drag a slash to cut in bulk — crossed wires go red-dashed *during* the drag so the
  cut is previewed and Esc-abortable. Each reports what it did ("Broke 3 links") and is one undo
  transaction; each is also in the context menu.
- **Details panel** (`graph_dock_panels_crusty.rs`) — in this order: the node's icon on a tile, its
  name and its type; one sentence on what it does, in plain words; what is wrong with it; for a
  node that moves bones, the skeleton from the front with those bones in color
  (`graph_bone_figure.rs`); every value, grouped under short headings (`group_of`), with the value a
  variable has now while the graph plays; and **Connections**: one row per wire that names the node
  at the other end and goes there on a click. With nothing selected it lists the problems of the
  graph, with a variable selected the nodes that use it.
- **No minimap.** At the zoom LOD ladder's L3/L4 the graph itself already reads as a map, so a
  minimap duplicates it in a worse form and costs a corner of canvas.
- **Organization** ships day one: groups (`C`, `⇧C` for a note), reroutes (one in, many out,
  insertable on a wire), named reroutes (declaration/usage pair, listed first in the palette),
  collapse to subgraph (`⌘G`), align & distribute for 3+ nodes (`⌥A`), view bookmarks (`⌘B`),
  purge-unused (`⌥⌘K`, confirms with a count).
- **Add-node palette** is the asset-picker shell at E3: `Tab` or double-click for unfiltered; drag
  off a pin and release on empty canvas for a type-filtered list (incompatible results stay at 45%
  with their type tag, never hidden); release on a node body auto-connects with no palette. New node
  lands with its wired pin at the drop point, nudging 8px until clear. It stays inside the canvas,
  shows a color per category and, at the bottom, what the highlighted node does.
- **Opening view**: a graph that fits at 80% or more (`READABLE_ZOOM`; a state machine: 60%) opens in full. A bigger
  one opens at 100% on the node it starts with (`opening_view`); `Home` shows all of it.
- **Variables**: the strip in the canvas is there only while the Variables tab is not docked.
- **Debugging** follows Unreal: octagon breakpoint in the header gutter (hollow grey = disabled,
  warning + `!` = invalid), paused node in `status.warning` with a mono PAUSED chip and the taken
  path tinted, watch chips (`input` @94%, mono, 10px right of the pin, dashed when not yet executed),
  newest-first execution trace, flow bubbles on active wires (see Wire routing). Debug-object picker lives in the graph
  toolbar, not the debug panel.
- **Copy / paste / duplicate (v1.2.2 — the largest functional gap).** Clipboard = a RON subset
  (nodes + edges + annotations), never an internal pointer set, so paste survives across graph
  tabs and editor sessions. Internal edges remap **by pin slug** (the existing edge-identity
  rule); boundary edges drop silently but report a count — "Pasted 6 nodes, 2 links dropped",
  the "Broke 3 links" convention. Paste lands at the cursor preserving relative layout, nudging
  8px until clear (the palette's drop rule). Cross-graph paste validates realm + registry;
  unresolvable nodes paste as `preserved` placeholders rather than vanishing (the `Raw`
  philosophy). `⌘D` duplicate = copy+paste at +16,+16, one transaction.
- **Auto-layout** (`⌥L`): layered Sugiyama-style — columns by depth, in-column order minimizes
  crossings — over the whole graph or the selection, one undo transaction; group boxes are fixed
  containers; pinned nodes never move. Never incremental or continuous — that fights the author.
  It compounds with the router: orthogonal routing pays off on ranked left-to-right structure.
- **Per-node previews**: registry opt-in `descriptor.preview: Option<PreviewKind>` — render
  target for material nodes, curve strip for animation, none for script (the common case pays
  nothing). 64×64 at L0 only, dropped from L1 down; per-frame render budget with round-robin
  refresh, never all at once.
- **Error navigation**: `F8` / `⇧F8` cycles validation errors newest-first, framing and
  selecting each anchor — the bookmark framing path reused.
- **Find in graph**: `⌘F` on canvas — filter field, non-matches dim to 45%, `↵` cycles matches
  and frames each; the settings-window search idiom (DESIGN-panels.md), not a new pattern.
- **Pin hover docs**: tooltip on the pin itself — type name + one descriptor doc line, after the
  standard 400ms delay — removes inspector round-trips exactly when wiring.
- **Culling + budget**: the LOD ladder governs detail per node, not node count — add viewport
  culling on node rects and wire segments, with one stated budget ("60fps at 2,000 nodes, 5,000
  edges") from which the crossing broadphase's ~2,000-segment cap is *derived*, not chosen
  separately.
- **Diff-friendly serialization**: nodes serialize in stable id order (never insertion/hash
  order) and positions round to whole pixels — cheap now, painful to retrofit once graphs live
  in version control.
- **Persistence**: node positions already live in the asset by design (`NodeInst.position`), along
  with groups, comments, subgraph refs and tints. Debug state wants the opposite: breakpoints,
  watches, bookmarks and the last view transform in a user-local sidecar keyed by asset path, so two
  people editing one graph don't fight over it.
- **Code delta** (`editor/graph_editor_crusty.rs`) in payoff order (history, all built): wire
  color from `pin_color(from_ty)` (ramp bright tone) · anchored errors instead of
  `error_overlay()`'s first-three-lines · `ROW_H` 18→22 and auto width 128–320 (was fixed 168) ·
  pin shapes · in-row `PropValue` widgets (keep `edit_popup()` for L1 and below) · search-first,
  pin-type-filtered `create_menu()` · group/comment divergence · zoom LOD thresholds ·
  v1.2: the orthogonal
  router (stubs / corner arcs / backward lane / min-dist fallback) + `WirePrefs` in
  `editor/graph_prefs.rs` · bubbles replace exec dashes · annotation `tint` / `font_scale` /
  `anchor` / `collapsed` fields · registry: `domain_registration(slug) -> Option<Option<u8>>` so
  `theme::domain_ramp_index()` can resolve keyed / unkeyed / unregistered domains.
