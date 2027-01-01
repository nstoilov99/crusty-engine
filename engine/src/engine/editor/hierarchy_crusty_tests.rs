//! The outliner under a pointer.

use std::collections::HashMap;

use crusty_gui::context::Context;
use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::style::Style;
use crusty_gui::text::{FontFamily, TextRenderer};
use crusty_gui::widgets::ScrollArea;
use hecs::{Entity, World};
use uuid::Uuid;

use super::asset_browser::AssetRegistry;
use super::document::{DropMode, DropTarget, Roots};
use super::hierarchy_crusty::{
    counted, hierarchy_panel, rows_in_view, HierarchyPanelCtx, NAME_END, WITH_LOCK,
};
use super::hierarchy_panel::{
    icon_x, letter_width, shorter_name, HierarchyPanel, HierarchyRequest, FLAG_WIDTH, ICON_GAP,
    ICON_SIZE, ROW_HEIGHT,
};
use super::keymap::Keymap;
use super::new_entity::NewEntity;
use super::Selection;
use crate::engine::ecs::components::{EntityGuid, Name};
use crate::engine::ecs::hierarchy::{id_of, set_parent};
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::SceneView;
use crate::engine::rendering::GpuContext;
use crate::engine::scene::editor_data::{EditorData, Flag, Folder, OutlinerEdit};

const SIZE: Vec2 = Vec2::new(300.0, 500.0);

struct Screen {
    ctx: Context,
    text: TextRenderer,
    time: f64,
    world: World,
    roots: Roots,
    panel: HierarchyPanel,
    selection: Selection,
}

impl Screen {
    fn new(world: World, roots: Vec<Entity>) -> Option<Self> {
        let gpu = GpuContext::for_tests()?;
        let mut ctx = Context::new();
        ctx.record_ui_tree(true);
        Some(Self {
            ctx,
            text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
            time: 0.0,
            world,
            roots: Roots::new(roots),
            panel: HierarchyPanel::new(),
            selection: Selection::new(),
        })
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, SIZE);
        self.ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: self.time,
            predicted_dt: 1.0 / 60.0,
            modifiers: Modifiers::empty(),
            events,
        });
        let ctx = HierarchyPanelCtx {
            panel: &mut self.panel,
            scene: SceneView::new(&self.world),
            scene_name: "Main",
            roots: &self.roots,
            selection: &mut self.selection,
            play_mode: PlayMode::Edit,
            icons: &HashMap::new(),
            world_object: None,
            has_keys: true,
            keymap: &Keymap::default(),
            assets: &AssetRegistry::default(),
        };
        self.ctx.run_root(&mut self.text, screen_rect, |ui| {
            hierarchy_panel(ui, screen_rect, ctx);
        });
        self.ctx.end_frame();
        let tree = self.ctx.ui_tree().unwrap();
        assert_eq!(tree.problems, [""; 0]);
        assert_eq!(tree.duplicates(), [""; 0]);
    }

    /// The text of the widget with this name, if it is there.
    fn says(&self, name: &str) -> Option<String> {
        let widgets = &self.ctx.ui_tree()?.widgets;
        let widget = widgets.iter().find(|it| it.name() == name);
        widget.map(|it| it.text.clone())
    }

    fn click(&mut self, widget: &str) {
        let pos = self.ctx.widget_point(widget);
        let pos = pos.unwrap_or_else(|e| panic!("{widget}: {e:?}"));
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            }]);
        }
        // So that the next one is no double click.
        self.time += 1.0;
        self.frame(vec![]);
    }

    fn press(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::empty(),
        }]);
        self.frame(vec![]);
    }

    /// Takes a row to another one, `part` of the way down that, and lets go.
    fn drag(&mut self, from: &str, to: &str, part: f32) -> Vec<HierarchyRequest> {
        let to = self.on_row(to, part);
        self.drag_to(from, to)
    }

    fn on_row(&self, row: &str, part: f32) -> Pos2 {
        let tree = self.ctx.ui_tree().unwrap();
        let row = format!("entities/{row}");
        let row = tree.widgets.iter().find(|it| it.path.ends_with(&row));
        let rect = row.unwrap().rect;
        Pos2::new(rect.center().x, rect.min.y + rect.height() * part)
    }

    fn drag_to(&mut self, from: &str, to: Pos2) -> Vec<HierarchyRequest> {
        let from = self.on_row(from, 0.5);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: MouseButton::Primary,
            pressed,
            modifiers: Modifiers::empty(),
        };
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![button(from, true)]);
        for _ in 0..2 {
            self.frame(vec![Event::PointerMoved(to)]);
        }
        self.frame(vec![button(to, false)]);
        self.frame(vec![]);
        self.panel.take_requests()
    }

    /// The names of all rows, and of those that are laid out.
    fn rows(&self) -> [Vec<String>; 2] {
        let widgets = &self.ctx.ui_tree().unwrap().widgets;
        let rows = widgets.iter().filter_map(|it| {
            let name = it.path.rsplit_once("entities/")?.1;
            (!name.contains('/')).then(|| (name.to_string(), it.rect.width() > 0.0))
        });
        let rows: Vec<_> = rows.collect();
        let shown = rows.iter().filter(|(_, is_shown)| *is_shown);
        [rows.iter().collect::<Vec<_>>(), shown.collect()]
            .map(|rows| rows.into_iter().map(|(name, _)| name.clone()).collect())
    }
}

macro_rules! screen {
    ($world:expr, $roots:expr) => {
        match Screen::new($world, $roots) {
            Some(screen) => screen,
            None => return,
        }
    };
}

#[test]
fn only_the_rows_in_view_are_laid_out() {
    let mut world = World::new();
    let mut spawn = |i: usize| world.spawn((Name::new(format!("E{i}")), EntityGuid::new()));
    let all: Vec<_> = (0..5000).map(&mut spawn).collect();
    let mut screen = screen!(world, all.clone());
    let last = all.len() - 1;
    for selected in [0, 2500, last, 0] {
        screen.selection.select(all[selected]);
        // It scrolls to what is selected, and the next frame shows it.
        screen.frame(vec![]);
        screen.frame(vec![]);
        let [rows, shown] = screen.rows();
        assert_eq!(rows.len(), all.len());
        assert!(shown.contains(&format!("E{selected}")));
        // The search is above them.
        let room = (SIZE.y / ROW_HEIGHT) as usize;
        assert!((room - 3..=room + 1).contains(&shown.len()), "{shown:?}");
        let start = rows.iter().position(|it| *it == shown[0]).unwrap();
        assert_eq!(rows[start..start + shown.len()], shown);
    }
    screen.click("entities/E3");
    assert_eq!(screen.selection.all(), [all[3]]);
}

#[test]
fn a_row_that_is_cut_in_half_is_in_view_and_no_other() {
    let shown = |top: f32, from: f32, to: f32| {
        let at = |y: f32| Pos2::new(0.0, 100.0 + y * ROW_HEIGHT);
        let clip = Rect::from_min_max(at(from), at(to));
        rows_in_view(100.0 - top * ROW_HEIGHT, clip, 5000)
    };
    assert_eq!(shown(0.0, 0.0, 10.0), 0..10);
    assert_eq!(shown(2000.0, 0.0, 10.0), 2000..2010);
    assert_eq!(shown(2000.5, 0.0, 10.0), 2000..2011);
    assert_eq!(shown(2000.0, 0.0, 9.5), 2000..2010);
    assert_eq!(shown(4995.0, 0.0, 10.0), 4995..5000);
    // Below something else in the same area, and all of it out of view.
    assert_eq!(shown(-1.0, 0.0, 10.0), 0..9);
    assert_eq!(shown(-20.0, 0.0, 10.0), 0..0);
    assert_eq!(shown(6000.0, 0.0, 10.0), 5000..5000);
}

#[test]
fn a_rename_brings_its_row_into_view() {
    let mut world = World::new();
    let mut spawn = |i: usize| world.spawn((Name::new(format!("E{i}")), EntityGuid::new()));
    let all: Vec<_> = (0..200).map(&mut spawn).collect();
    let child = world.spawn((Name::new("child"), EntityGuid::new()));
    assert!(set_parent(&mut world, child, all[190]));
    let id = |it| id_of(&world, it).unwrap();
    let (last, child, first) = (id(all[199]), id(child), id(all[0]));
    let mut screen = screen!(world, all.clone());
    let is_open = |screen: &mut Screen| {
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        let widgets = &screen.ctx.ui_tree().unwrap().widgets;
        let field = widgets.iter().find(|it| it.path.ends_with("/rename"));
        field.is_some() && !screen.panel.rename_needs_focus
    };
    screen.panel.start_rename(last, "E199".into());
    assert!(is_open(&mut screen));
    // Closed, and not what was searched for.
    screen.panel.search_text = "E5".into();
    screen.panel.start_rename(child, "child".into());
    assert!(is_open(&mut screen));
    assert_eq!(screen.panel.search_text, "");
    // One that is gone, or that a search leaves out.
    screen.panel.start_rename(Uuid::from_u128(5), String::new());
    assert!(!is_open(&mut screen));
    assert_eq!(screen.panel.renaming, None);
    screen.panel.start_rename(first, "E0".into());
    assert!(is_open(&mut screen));
    screen.panel.search_text = "E7".into();
    assert!(!is_open(&mut screen));
    assert_eq!(screen.panel.renaming, None);
}

#[test]
fn a_rename_that_is_scrolled_away_ends_with_a_click_elsewhere() {
    let mut world = World::new();
    let mut spawn = |i: usize| world.spawn((Name::new(format!("E{i}")), EntityGuid::new()));
    let all: Vec<_> = (0..200).map(&mut spawn).collect();
    let mut screen = screen!(world, all.clone());
    let id = id_of(&screen.world, all[3]).unwrap();
    screen.panel.start_rename(id, "E3".into());
    screen.frame(vec![]);
    screen.frame(vec![]);
    screen.frame(vec![Event::Text("Lamp".into())]);
    screen.frame(vec![Event::PointerMoved(Pos2::new(100.0, 300.0))]);
    for _ in 0..100 {
        screen.frame(vec![Event::Scroll(Vec2::new(0.0, -400.0))]);
    }
    assert_eq!(screen.panel.renaming, Some(id));
    assert!(screen.panel.take_requests().is_empty());

    // Below the last row there is a place without one.
    let widgets = &screen.ctx.ui_tree().unwrap().widgets;
    let last = widgets.iter().find(|it| it.path.ends_with("entities/E199"));
    let end = last.unwrap().rect.max.y;
    assert!(end <= SIZE.y - ROW_HEIGHT, "{end}");

    screen.click("entities/E198");
    let requests = screen.panel.take_requests();
    let is_it = |it: &HierarchyRequest| {
        matches!(it, HierarchyRequest::Rename(entity, name)
            if *entity == all[3] && name.contains("Lamp"))
    };
    assert!(requests.iter().any(is_it), "{requests:?}");
    assert_eq!(screen.panel.renaming, None);
}

#[test]
fn a_search_opens_the_way_and_says_when_there_is_none() {
    let mut world = World::new();
    let [root, middle, leaf, other] = ["Root", "Middle", "Leaf", "Other"]
        .map(|name| world.spawn((Name::new(name), EntityGuid::new())));
    assert!(set_parent(&mut world, middle, root));
    assert!(set_parent(&mut world, leaf, middle));
    let mut screen = screen!(world, vec![root, other]);
    let rows = |screen: &mut Screen| {
        screen.frame(vec![]);
        screen.frame(vec![]);
        screen.rows()[1].clone()
    };
    assert_eq!(rows(&mut screen), ["Root", "Other"]);
    screen.panel.search_text = "leAF".into();
    assert_eq!(rows(&mut screen), ["Root", "Middle", "Leaf"]);
    // Two of the rows only lead to it: the last line says what was found.
    assert_eq!(screen.says("count").as_deref(), Some("1 of 4 found"));
    // The search holds it open: the arrow does nothing, also not for later.
    let open = screen.panel.expanded.clone();
    let tree = screen.ctx.ui_tree().unwrap();
    let arrow = |it: &&crusty_gui::ui_tree::WidgetNode| it.path.ends_with("Root/expand");
    let arrow = tree.widgets.iter().find(arrow).unwrap().path.clone();
    screen.click(&arrow);
    assert_eq!(rows(&mut screen), ["Root", "Middle", "Leaf"]);
    assert_eq!(screen.panel.expanded, open);
    // What is found is not opened for it.
    screen.panel.search_text = "middle".into();
    assert_eq!(rows(&mut screen), ["Root", "Middle"]);
    screen.panel.search_text = "zzz".into();
    assert_eq!(rows(&mut screen), [""; 0]);
    let tree = screen.ctx.ui_tree().unwrap();
    let says = |it: &&crusty_gui::ui_tree::WidgetNode| it.path.ends_with("nothing_found");
    let text = tree.widgets.iter().find(says).map(|it| it.text.clone());
    assert_eq!(text.as_deref(), Some("Nothing matches \u{201C}zzz\u{201D}"));
    assert_eq!(screen.says("count").as_deref(), Some("0 of 4 found"));
    let clear = tree.widgets.iter().find(|it| it.name() == "clear_search");
    let clear = clear.unwrap().path.clone();
    screen.click(&clear);
    assert_eq!(rows(&mut screen), ["Root", "Other"]);
}

#[test]
fn a_search_without_the_selected_one_has_the_way_back_to_it() {
    let mut world = World::new();
    let [root, other] =
        ["Root", "Other"].map(|name| world.spawn((Name::new(name), EntityGuid::new())));
    let mut screen = screen!(world, vec![root, other]);
    screen.selection.select(other);
    screen.frame(vec![]);
    assert!(screen.says("show selection").is_none());
    screen.panel.search_text = "root".into();
    screen.frame(vec![]);
    screen.frame(vec![]);
    let reveal = screen.says("show selection");
    assert_eq!(reveal.as_deref(), Some("Show Other"));
    // The way back is below the rows, so a row that is clicked stays where it is.
    let before = screen.on_row("Root", 0.5);
    screen.selection.select(root);
    screen.frame(vec![]);
    assert!(screen.says("show selection").is_none());
    assert_eq!(screen.on_row("Root", 0.5), before);
    screen.selection.select(other);
    screen.frame(vec![]);
    screen.click("show selection");
    assert!(screen.panel.search_text.is_empty());
    assert!(screen.selection.is_selected(other));
}

#[test]
fn the_keys_go_from_the_search_into_the_rows() {
    let mut world = World::new();
    let [root, child, other] =
        ["Root", "Child", "Other"].map(|name| world.spawn((Name::new(name), EntityGuid::new())));
    assert!(set_parent(&mut world, child, root));
    let mut screen = screen!(world, vec![root, other]);
    screen.frame(vec![]);
    screen.click("search");
    screen.press(Key::ArrowDown);
    assert_eq!(screen.selection.all(), [root]);
    screen.press(Key::ArrowRight);
    screen.press(Key::ArrowDown);
    assert_eq!(screen.selection.all(), [child]);
    screen.press(Key::ArrowLeft);
    screen.press(Key::ArrowLeft);
    assert_eq!(screen.rows()[1], ["Root", "Other"]);
    // Enter in the search selects what it found and shows it among all the others.
    screen.click("search");
    screen.frame(vec![Event::Text("child".into())]);
    screen.frame(vec![]);
    screen.press(Key::Enter);
    assert_eq!(screen.selection.all(), [child]);
    assert!(screen.panel.search_text.is_empty());
    assert_eq!(screen.rows()[1], ["Root", "Child", "Other"]);
    // And the next key goes on from there.
    screen.press(Key::ArrowDown);
    assert_eq!(screen.selection.all(), [other]);
}

#[test]
fn a_scene_with_nothing_in_it_says_how_to_begin() {
    let mut screen = screen!(World::new(), vec![]);
    screen.frame(vec![]);
    assert_eq!(screen.says("count").as_deref(), Some("0 entities"));
    let add = screen.ctx.ui_tree().unwrap().widgets.iter();
    let add = add.clone().find(|it| it.name() == "add_first");
    let add = add.unwrap().path.clone();
    screen.click(&add);
    // The list of the Add beside the search.
    screen.click("add/Cube");
    let added = HierarchyRequest::Add(NewEntity::Cube);
    assert_eq!(screen.panel.take_requests(), [added]);
}

/// `Street` with `Lamps` and `b` in it, then `a` and `c` with a child. Everything is open.
fn sorted() -> Option<(Screen, [Entity; 3], [Uuid; 2])> {
    let mut world = World::new();
    let [a, b, c, child] =
        ["a", "b", "c", "child"].map(|name| world.spawn((Name::new(name), EntityGuid::new())));
    assert!(set_parent(&mut world, child, c));
    let id = |it| id_of(&world, it).unwrap();
    let [street, lamps] = [1, 2].map(Uuid::from_u128);
    let mut editor = EditorData::default();
    for (id, name, parent) in [(street, "Street", None), (lamps, "Lamps", Some(street))] {
        let name = name.to_string();
        editor.set(OutlinerEdit::Folder(id, Some(Folder { name, parent })));
    }
    editor.set(OutlinerEdit::Inside(id(b), Some(street)));
    let open = [street, id(c)];
    let mut screen = Screen::new(world, vec![])?;
    screen.roots = Roots::with(vec![a, b, c], editor);
    screen.panel.expanded.extend(open);
    screen.frame(vec![]);
    screen.frame(vec![]);
    Some((screen, [a, b, c], [street, lamps]))
}

#[test]
fn folders_come_first_and_open_with_a_click() {
    let Some((mut screen, [_, b, _], _)) = sorted() else {
        return;
    };
    let rows = |screen: &Screen| screen.rows()[1].join(" ");
    assert_eq!(rows(&screen), "Street Lamps b a c child");
    screen.click("entities/Street");
    assert_eq!(rows(&screen), "Street a c child");
    assert_eq!(screen.selection.all(), []);
    // A double-click is one of them.
    let street = screen.ctx.widget_point("entities/Street").unwrap();
    for pressed in [true, false, true, false] {
        screen.frame(vec![Event::PointerButton {
            pos: street,
            button: MouseButton::Primary,
            pressed,
            modifiers: Modifiers::empty(),
        }]);
    }
    screen.time += 1.0;
    screen.frame(vec![]);
    assert_eq!(rows(&screen), "Street Lamps b a c child");
    screen.click("entities/Street");
    // A click in the picture opens the way to it.
    screen.selection.select(b);
    screen.frame(vec![]);
    screen.frame(vec![]);
    assert_eq!(rows(&screen), "Street Lamps b a c child");
    screen.click("entities/Street");
    for (search, found) in [
        ("b", "Street b"),
        ("lamps", "Street Lamps"),
        ("child", "c child"),
    ] {
        screen.panel.search_text = search.into();
        screen.frame(vec![]);
        screen.frame(vec![]);
        assert_eq!(rows(&screen), found);
    }
}

#[test]
fn a_row_is_dropped_into_a_folder() {
    let Some((mut screen, [a, b, c], [street, lamps])) = sorted() else {
        return;
    };
    let drop = |source, target| vec![HierarchyRequest::Drop { source, target }];
    let into = |folder| DropTarget::Folder(Some(folder));
    assert_eq!(screen.drag("a", "Lamps", 0.1), drop(a, into(lamps)));
    let below = DropTarget::Row(b, DropMode::InsertBelow);
    assert_eq!(screen.drag("a", "b", 0.9), drop(a, below));
    // Not next to one that goes with it, nor below itself.
    screen.selection.select(a);
    screen.selection.add(c);
    screen.frame(vec![]);
    assert_eq!(screen.drag("a", "c", 0.9), []);
    assert_eq!(screen.drag("a", "child", 0.5), []);
    assert_eq!(screen.drag("a", "Street", 0.5), drop(a, into(street)));

    assert_eq!(screen.drag("Street", "Lamps", 0.5), [], "it is in itself");
    assert_eq!(screen.drag("Lamps", "a", 0.5), []);
    assert_eq!(screen.drag("Lamps", "Street", 0.5).len(), 1);
}

#[test]
fn the_root_of_a_prefab_is_not_dropped_below_the_rows() {
    let mut world = World::new();
    let [root, child] =
        ["root", "child"].map(|name| world.spawn((Name::new(name), EntityGuid::new())));
    assert!(set_parent(&mut world, child, root));
    let open = id_of(&world, root).unwrap();
    let Some(mut screen) = Screen::new(world, vec![root]) else {
        return;
    };
    screen.panel.expanded.insert(open);
    screen.frame(vec![]);
    screen.frame(vec![]);
    // Above the line that counts them.
    let below = Pos2::new(SIZE.x / 2.0, SIZE.y - 40.0);
    let target = DropTarget::Folder(None);
    let drop = |source| vec![HierarchyRequest::Drop { source, target }];
    assert_eq!(screen.drag_to("root", below), drop(root));
    screen.panel.in_prefab = true;
    assert_eq!(screen.drag_to("root", below), []);
    assert_eq!(screen.drag_to("child", below), drop(child));
    // They go together, or not at all.
    screen.selection.select(root);
    screen.selection.add(child);
    assert_eq!(screen.drag_to("child", below), []);
}

#[test]
fn the_eye_and_the_lock_are_for_all_that_is_selected() {
    let Some((mut screen, [a, b, c], [street, _])) = sorted() else {
        return;
    };
    let id = |it| id_of(&screen.world, it).unwrap();
    let [a_id, b_id, c_id] = [a, b, c].map(id);
    screen.selection.select(a);
    screen.selection.add(c);
    screen.frame(vec![]);
    let mut click = |widget: &str| {
        screen.click(&format!("entities/{widget}"));
        match &screen.panel.take_requests()[..] {
            [HierarchyRequest::Outliner(changes, what)] => {
                for change in changes {
                    screen.roots.edit(change.clone());
                }
                let ids = changes.iter().map(|it| match it {
                    OutlinerEdit::Flag(flag, id, on) => (*flag, *id, *on),
                    _ => panic!("{it:?}"),
                });
                (what.clone(), ids.collect::<Vec<_>>())
            }
            other => panic!("{other:?}"),
        }
    };
    let (hidden, locked) = (Flag::Hidden, Flag::Locked);
    let both = vec![(hidden, a_id, true), (hidden, c_id, true)];
    assert_eq!(click("c/visible"), ("Hide 2 Entities".into(), both));
    let one = vec![(locked, b_id, true)];
    assert_eq!(click("b/locked"), ("Lock b".into(), one));
    let folder = vec![(hidden, street, true)];
    assert_eq!(click("Street/visible"), ("Hide Street".into(), folder));
    let back = vec![(hidden, a_id, false), (hidden, c_id, false)];
    assert_eq!(click("a/visible"), ("Show 2 Entities".into(), back));
    // It says what is so, whatever the reason is.
    screen.frame(vec![]);
    let tree = screen.ctx.ui_tree().unwrap();
    let is_on = |path: &str| {
        let path = format!("entities/{path}");
        let widget = tree.widgets.iter().find(|it| it.path.ends_with(&path));
        widget.unwrap().checked.unwrap()
    };
    assert!(!is_on("Lamps/visible") && !is_on("b/visible") && is_on("a/visible"));
    assert!(is_on("b/locked") && !is_on("a/locked"));
    // The folder hides it, so it has nothing to show or to hide on its own.
    screen.click("entities/b/visible");
    assert_eq!(screen.panel.take_requests(), []);
}

#[test]
fn a_deleted_folder_leaves_what_was_in_it() {
    let Some((mut screen, [a, b, _], [street, lamps])) = sorted() else {
        return;
    };
    let scene = SceneView::new(&screen.world);
    let id = |it| id_of(&screen.world, it).unwrap();
    let done = |panel: &mut HierarchyPanel, roots: &mut Roots| match &panel.take_requests()[..] {
        [HierarchyRequest::Outliner(changes, _)] => {
            for change in changes {
                roots.edit(change.clone());
            }
        }
        other => panic!("{other:?}"),
    };
    let panel = &mut screen.panel;
    panel.add_folder(scene, &EditorData::default(), Some(lamps), &[id(a)]);
    let new = panel.renaming.unwrap();
    done(panel, &mut screen.roots);
    panel.delete_folder(scene, &screen.roots, street);
    done(panel, &mut screen.roots);
    let editor = screen.roots.editor();
    assert_eq!(editor.folders().len(), 2);
    assert_eq!(editor.folders()[&lamps].parent, None);
    assert_eq!(editor.folders()[&new].parent, Some(lamps));
    assert_eq!([a, b].map(|it| editor.folder_of(id(it))), [Some(new), None]);
}

#[test]
fn the_last_line_counts_what_is_found_and_what_is_selected() {
    let says = |found, selected| counted(found, selected, 28).remove(0);
    assert_eq!(says(None, 0), "28 entities");
    assert_eq!(says(None, 2), "2 of 28 selected");
    assert_eq!(says(Some(3), 0), "3 of 28 found");
    assert_eq!(says(Some(1), 1), "1 found · 1 selected");
    assert_eq!(counted(Some(1), 1, 28), ["1 found · 1 selected", "1 found"]);
}

#[test]
fn a_name_is_cut_in_the_middle_and_keeps_what_tells_it_apart() {
    let beside = ["Ramp 15", "Ramp 15 Landing", "Ramp 30 Landing", "Stair 1"].map(String::from);
    let cut = |name: &str, beside: &[String], most: usize| {
        shorter_name(name, beside, most as f32, |_| 1.0)
    };
    assert_eq!(cut("Ramp 15 Landing", &beside, 15), "Ramp 15 Landing");
    assert_eq!(cut("Ramp 15 Landing", &[], 12), "Ramp…Landing");
    // "Ramp…Landing" is what the other one would be called, too.
    assert_eq!(cut("Ramp 15 Landing", &beside, 13), "…15 Landing");
    let step = ["gym_step_0_down_0", "gym_step_1_down_1", "gym_step_0_up_1"].map(String::from);
    assert_eq!(cut("gym_step_0_down_1", &step, 14), "…step_0_down_1");
    assert_eq!(cut("gym_step_0_down_1", &step, 9), "…0_down_1");
    assert_eq!(cut("Defeated", &[], 5), "De…ed");
    // Without room for a whole last word and what tells them apart, that they differ comes first.
    for room in [7, 9] {
        let cut = |name: &str| cut(name, &beside, room);
        assert_ne!(cut("Ramp 15 Landing"), cut("Ramp 30 Landing"));
    }
}

/// The names of the scene with the most that are alike, and those of ramps.
fn names_alike() -> [Vec<String>; 2] {
    let scene = include_str!("../../../../content/scenes/greybox.scene");
    let names = scene.lines().filter_map(|line| {
        let name = line.trim().strip_prefix("name: \"gym")?;
        Some(format!("gym{}", name.strip_suffix("\",")?))
    });
    let degrees = [15, 30, 40, 44, 46, 50, 60];
    let ramps = degrees.map(|it| [format!("Ramp {it}"), format!("Ramp {it} Landing")]);
    [names.collect(), ramps.into_iter().flatten().collect()]
}

#[test]
fn no_two_names_read_the_same_in_a_narrow_panel() {
    let Some(gpu) = GpuContext::for_tests() else {
        return;
    };
    let mut text = TextRenderer::new(gpu.device.clone(), [1024, 1024]);
    let font = Style::default().fonts.body;
    let mut wide = |it: &str| text.measure_family(it, font, None, FontFamily::Ui).x;
    for names in names_alike() {
        assert!(names.len() > 10);
        for panel in [140.0, 180.0, 220.0] {
            let to_name = icon_x(false) + ICON_SIZE + ICON_GAP;
            let flags = FLAG_WIDTH * if panel < WITH_LOCK { 1.0 } else { 2.0 };
            let room = panel - ScrollArea::GUTTER - to_name - flags - NAME_END;
            let mut seen = HashMap::new();
            for name in &names {
                let shown = shorter_name(name, &names, room, |it| letter_width(it, &mut wide));
                assert!(wide(&shown) <= room + 1.0, "{shown} at {panel}");
                assert!(shown.matches('…').count() <= 1, "{shown} at {panel}");
                let last = name.rsplit([' ', '_']).next().unwrap();
                // Beside the eye, 140 px have no room for "15 Landing": that they differ comes first.
                let is_whole = shown.ends_with(last);
                assert!(is_whole || panel < 180.0, "{shown} at {panel}");
                let other = seen.insert(shown.clone(), name);
                assert_eq!(other, None, "{shown} is {name}, too, at {panel}");
            }
        }
    }
}

#[test]
fn keyboard_add_waits_for_a_choice() {
    for key in [Key::Enter, Key::Space] {
        let Some(mut screen) = Screen::new(World::new(), vec![]) else {
            return;
        };
        screen.frame(vec![]);
        screen.click("search");
        screen.press(Key::Tab);
        assert!(screen.ctx.ui_tree().unwrap().find("add").unwrap().focused);
        let mut events = vec![Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::empty(),
        }];
        if key == Key::Space {
            events.push(Event::Text(" ".into()));
        }
        screen.frame(events);
        screen.frame(vec![]);
        assert!(screen.panel.take_requests().is_empty());
        assert!(screen.ctx.widget_point("add/Cube").is_ok());
        let tree = screen.ctx.ui_tree().unwrap();
        let search = tree.widgets.iter().find(|it| it.focused).unwrap();
        assert_eq!(search.value.as_deref(), Some(""));
        screen.press(Key::Enter);
        assert_eq!(
            screen.panel.take_requests(),
            [HierarchyRequest::Add(NewEntity::Empty)]
        );
    }
}
