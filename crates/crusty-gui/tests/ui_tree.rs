//! The UI tree through real `Ui` frames: every built-in widget puts itself
//! in it under a readable path, containers name what they hold, and a dock
//! panel's paths do not depend on where the panel is docked.

#![cfg(feature = "vulkano-renderer")]

#[macro_use]
mod common;

use crusty_gui::context::Ui;
use crusty_gui::dock::{
    DockArea, DockNode, DockResponse, DockState, ExternalDrag, Leaf, is_drop_target,
};
use crusty_gui::id::Id;
use crusty_gui::input::{Event, Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::{Lookup, UiTree, WidgetKind};
use crusty_gui::widgets::{
    Button, Canvas, CanvasView, Checkbox, CollapsingHeader, ColorPicker, Column, ComboBox,
    DragValue, FilterChip, ImageButton, Radio, Slider, Splitter, Table, TextEdit, Toggle, TreeNode,
    Window,
};

/// The last frame's tree after drawing `build` twice (popups and windows
/// take a frame to settle).
fn tree_of(h: &mut common::Harness, mut build: impl FnMut(&mut Ui)) -> UiTree {
    h.ctx.record_ui_tree(true);
    h.run_frames(2, &mut build);
    h.ctx.ui_tree().expect("recording is on").clone()
}

fn kinds(tree: &UiTree) -> Vec<(&str, WidgetKind)> {
    tree.widgets
        .iter()
        .map(|w| (w.path.as_str(), w.kind))
        .collect()
}

#[test]
fn nothing_is_recorded_until_asked() {
    let mut h = harness_or_skip!([300, 200]);
    h.frame(Vec::new(), |ui| {
        ui.button("Save");
    });
    assert!(h.ctx.ui_tree().is_none());
    h.ctx.record_ui_tree(true);
    h.frame(Vec::new(), |ui| {
        ui.button("Save");
    });
    assert_eq!(
        kinds(h.ctx.ui_tree().expect("on")),
        [("Save", WidgetKind::Button)]
    );
}

#[test]
fn every_built_in_widget_is_in_the_tree() {
    let mut h = harness_or_skip!([900, 700]);
    let (mut flag, mut on, mut choice, mut amount, mut x) = (true, false, 1u8, 0.5f32, 2.0f32);
    let (mut text, mut option, mut selected) = (String::from("hello"), 0u8, 0u32);
    let mut view = CanvasView::default();
    let tree = tree_of(&mut h, |ui| {
        ui.named("panel", |ui| {
            Button::new("Save").show(ui);
            Checkbox::new(&mut flag, "Visible").show(ui);
            Toggle::new(&mut on, "Snap").show(ui);
            Radio::new(&mut choice, 1u8, "World").show(ui);
            ui.name_next("speed");
            Slider::new(&mut amount, 0.0..=1.0).show(ui);
            ui.name_next("x");
            DragValue::new(&mut x).show(ui);
            ui.name_next("search");
            TextEdit::new(&mut text).show(ui);
            ComboBox::new("Mode")
                .selected_text("Fast")
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut option, 0u8, "Fast");
                });
            ui.selectable_value(&mut option, 1u8, "Slow");
            FilterChip::new("Errors").active(true).show(ui);
            CollapsingHeader::new("Transform")
                .default_open(true)
                .show(ui, |ui| {
                    ui.button("Reset");
                });
            ui.name_next("pick");
            ImageButton::new(TextureId(0), Vec2::splat(16.0)).show(ui);
            ui.menu_bar(|ui| {
                ui.menu_button("File", |ui| {
                    ui.menu_item("Open");
                })
            });
            TreeNode::new(&mut selected, 1u32, "Root")
                .default_open(true)
                .show(ui, |ui, selection| {
                    TreeNode::new(selection, 2u32, "Child")
                        .leaf(true)
                        .show(ui, |_, _| {});
                });
            Table::new("assets")
                .column(Column::new("Name", 120.0).sortable(true))
                .show(ui, |body| {
                    body.rows(2, |_, row| {
                        row.cell(|ui| {
                            ui.button("Open");
                        });
                    });
                });
            ui.name_next("status");
            ui.label("3 items");
            ui.label("not named, so not in the tree");
        });
        Window::new("Settings").show(ui, |ui| {
            ui.button("Apply");
        });
    });

    assert_eq!(tree.problems, Vec::<String>::new());
    assert_eq!(tree.duplicates(), Vec::<&str>::new());
    assert_eq!(tree.unnamed().count(), 0, "{:?}", kinds(&tree));
    assert_eq!(
        kinds(&tree),
        [
            ("panel/Save", WidgetKind::Button),
            ("panel/Visible", WidgetKind::Checkbox),
            ("panel/Snap", WidgetKind::Toggle),
            ("panel/World", WidgetKind::Radio),
            ("panel/speed", WidgetKind::Slider),
            ("panel/x", WidgetKind::DragValue),
            ("panel/search", WidgetKind::TextEdit),
            ("panel/Mode", WidgetKind::ComboBox),
            ("panel/Slow", WidgetKind::Selectable),
            ("panel/Errors", WidgetKind::Chip),
            ("panel/Transform", WidgetKind::Header),
            ("panel/Transform/Reset", WidgetKind::Button),
            ("panel/pick", WidgetKind::Button),
            ("panel/File", WidgetKind::Menu),
            ("panel/Root", WidgetKind::TreeNode),
            ("panel/Root/Child", WidgetKind::TreeNode),
            ("panel/Name", WidgetKind::Column),
            ("panel/row0/Open", WidgetKind::Button),
            ("panel/row1/Open", WidgetKind::Button),
            ("panel/status", WidgetKind::Label),
            ("Settings", WidgetKind::Window),
            ("Settings/collapse", WidgetKind::Button),
            ("Settings/Apply", WidgetKind::Button),
        ]
    );

    let state = |path: &str| {
        let w = tree.find(path).expect(path);
        (w.checked, w.value.clone())
    };
    assert_eq!(state("panel/Visible"), (Some(true), None));
    assert_eq!(state("panel/Snap"), (Some(false), None));
    assert_eq!(state("panel/World"), (Some(true), None));
    assert_eq!(state("panel/speed"), (None, Some("0.5".into())));
    assert_eq!(state("panel/search"), (None, Some("hello".into())));
    assert_eq!(state("panel/Mode"), (None, Some("Fast".into())));
    assert_eq!(state("panel/Slow"), (Some(false), None));
    assert_eq!(state("panel/Transform"), (Some(true), None));
    assert_eq!(tree.find("panel/status").expect("label").text, "3 items");
    assert!(
        tree.find("panel/x")
            .expect("x")
            .value
            .as_deref()
            .is_some_and(|v| v.contains('2'))
    );

    // The window's widgets are in its area, the panel's in the root UI.
    assert_eq!(tree.find("panel/Save").expect("save").area(), None);
    let window = tree.find("Settings").expect("window").area();
    assert!(window.is_some());
    assert_eq!(tree.find("Settings/Apply").expect("apply").area(), window);

    // Canvas and splitter take the whole space, so they get a frame of
    // their own.
    let tree = tree_of(&mut h, |ui| {
        Splitter::horizontal("sides").show(
            ui,
            |ui| {
                Canvas::new().show(ui, &mut view, |_, _| {});
            },
            |ui| {
                ui.button("Right");
            },
        );
    });
    assert_eq!(
        kinds(&tree),
        [
            ("sides", WidgetKind::Splitter),
            ("canvas", WidgetKind::Canvas),
            ("Right", WidgetKind::Button),
        ]
    );
}

#[test]
fn an_open_menu_and_combo_box_name_their_items() {
    let mut h = harness_or_skip!([400, 300]);
    h.ctx.record_ui_tree(true);
    let mut option = 0u8;
    let mut build = |ui: &mut Ui| {
        ui.menu_bar(|ui| {
            ui.menu_button("Edit", |ui| {
                ui.name_next("undo");
                ui.menu_item_enabled("Undo Move", false);
                ui.submenu("Panels", |ui| {
                    ui.menu_item("Console");
                });
            });
        });
        ComboBox::new("Mode").show_ui(ui, |ui| {
            ui.selectable_value(&mut option, 1u8, "Slow");
        });
    };
    h.frame(Vec::new(), &mut build);
    let at = |h: &common::Harness, path: &str| {
        h.ctx
            .ui_tree()
            .expect("on")
            .find(path)
            .expect(path)
            .center()
    };

    // Menus open on the press.
    let edit = at(&h, "Edit");
    h.frame(common::click(edit), &mut build);
    h.frame(common::release(edit), &mut build);
    let tree = h.ctx.ui_tree().expect("on").clone();
    let undo = tree.find("Edit/undo").expect("named item");
    assert_eq!(
        (undo.kind, undo.enabled, undo.text.as_str()),
        (WidgetKind::MenuItem, false, "Undo Move")
    );
    assert_eq!(
        tree.find("Edit/Panels").expect("submenu").kind,
        WidgetKind::Menu
    );
    // The menu is a floating area over the root UI.
    assert!(undo.area().is_some());
    assert_eq!(h.ctx.area_at(undo.center()), undo.area());
    assert_eq!(h.ctx.area_at(edit), None);

    let panels = at(&h, "Edit/Panels");
    h.frame(common::click(panels), &mut build);
    h.frame(common::release(panels), &mut build);
    assert!(
        h.ctx
            .ui_tree()
            .expect("on")
            .find("Edit/Panels/Console")
            .is_ok()
    );

    // Close the menu, open the combo box.
    let outside = Pos2::new(390.0, 290.0);
    h.frame(common::click(outside), &mut build);
    h.frame(common::release(outside), &mut build);
    let mode = at(&h, "Mode");
    h.frame(common::click(mode), &mut build);
    h.frame(common::release(mode), &mut build);
    let tree = h.ctx.ui_tree().expect("on");
    assert!(tree.find("Edit/undo").is_err(), "the menu closed");
    assert_eq!(
        tree.find("Mode/Slow").expect("option").kind,
        WidgetKind::Selectable
    );
}

/// The pointer rests on a row of the menu while the keys go through it.
#[test]
fn a_submenu_that_a_key_opened_stays_until_the_pointer_moves() {
    let mut h = harness_or_skip!([500, 300]);
    h.ctx.record_ui_tree(true);
    let build = |ui: &mut Ui| {
        ui.menu_bar(|ui| {
            ui.menu_button("File", |ui| {
                ui.menu_item("New");
                ui.submenu("Open Recent", |ui| {
                    ui.menu_item("Demo");
                });
                ui.submenu("Export", |ui| {
                    ui.menu_item("Mesh");
                });
            });
        });
    };
    let key = |key| Event::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::empty(),
    };
    let at = |h: &common::Harness, path: &str| {
        let tree = h.ctx.ui_tree().expect("on");
        tree.find(path).expect(path).center()
    };
    let is_there = |h: &common::Harness, path: &str| {
        let tree = h.ctx.ui_tree().expect("on");
        tree.find(path).is_ok()
    };
    h.frame(Vec::new(), build);
    let file = at(&h, "File");
    h.frame(common::click(file), build);
    h.frame(common::release(file), build);
    // Over a row that opens nothing, and then over another submenu, which opens by itself.
    for row in ["File/New", "File/Export"] {
        let rests = at(&h, row);
        h.frame(vec![Event::PointerMoved(rests)], build);
        h.run_frames(20, build);
        // To the first row, if the keys are not in the menu yet, and to the second one.
        if h.ctx.memory.focused_widget.is_none() {
            h.frame(vec![key(Key::ArrowDown)], build);
            h.frame(vec![key(Key::ArrowDown)], build);
        }
        let recent = h.ctx.memory.focused_widget;
        h.frame(vec![key(Key::ArrowRight)], build);
        h.run_frames(20, build);
        assert!(is_there(&h, "File/Open Recent/Demo"), "{row}");
        assert!(!is_there(&h, "File/Export/Mesh"), "{row}");
        assert_ne!(h.ctx.memory.focused_widget, recent, "the keys are in it");

        let moved = Pos2::new(rests.x + 1.0, rests.y);
        h.frame(vec![Event::PointerMoved(moved)], build);
        h.frame(Vec::new(), build);
        assert!(!is_there(&h, "File/Open Recent/Demo"), "{row}");
        assert_eq!(h.ctx.memory.focused_widget, recent, "back on its row");
    }
}

#[test]
fn a_region_drawn_by_hand_needs_a_name() {
    let mut h = harness_or_skip!([300, 200]);
    let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(50.0, 20.0));
    let tree = tree_of(&mut h, |ui| {
        ui.interact(Id::new("first"), rect);
        ui.name_next("row:Player");
        ui.interact(Id::new("second"), rect);
        let id = Id::new("third");
        ui.interact(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::Selectable, "Enemy", rect) {
            node.checked = Some(true);
        }
    });
    assert_eq!(
        kinds(&tree),
        [
            ("?1", WidgetKind::Region),
            ("row:Player", WidgetKind::Region),
            ("Enemy", WidgetKind::Selectable),
        ]
    );
    assert_eq!(tree.unnamed().count(), 1);
}

#[test]
fn a_widget_scrolled_out_of_view_is_listed_but_not_visible() {
    let mut h = harness_or_skip!([300, 200]);
    let tree = tree_of(&mut h, |ui| {
        ui.scroll_area(60.0, |ui| {
            for i in 0..20 {
                ui.button(format!("Item {i}"));
            }
        });
    });
    assert!(tree.find("Item 0").expect("first").visible());
    assert!(!tree.find("Item 19").expect("last").visible());
}

/// The tree of a dock laid out as `root`, whose panels draw the same
/// widgets wherever they are.
fn dock_tree(h: &mut common::Harness, mut root: DockNode) -> UiTree {
    let mut state = DockState::default();
    let screen = h.screen_rect();
    tree_of(h, |ui| {
        DockArea::new(&mut root, &mut state).show_in(ui, screen, |ui, tab| {
            ui.button(format!("Refresh {tab}"));
            ui.named("Transform", |ui| {
                ui.button("Reset");
            });
        });
    })
}

/// As in a layout file from which somebody took a tab.
#[test]
fn a_tab_in_front_that_is_not_there_is_the_last_one() {
    let mut h = harness_or_skip!([180, 200]);
    for active in [2, usize::MAX] {
        let tabs = ["hierarchy", "inspector"].map(String::from).to_vec();
        let tree = dock_tree(&mut h, DockNode::Leaf(Leaf::new(tabs, active)));
        assert!(tree.find("dock/inspector/Refresh inspector").is_ok());
    }
}

#[test]
fn a_panel_keeps_its_paths_wherever_it_is_docked() {
    let mut h = harness_or_skip!([900, 600]);
    let leaf = |tab: &str| DockNode::leaf(tab.to_string());
    let side_by_side = DockNode::split_h(
        0.3,
        leaf("hierarchy"),
        DockNode::split_h(0.6, leaf("viewport:0"), leaf("inspector")),
    );
    let moved = DockNode::split_v(
        0.5,
        DockNode::split_h(0.5, leaf("inspector"), leaf("viewport:0")),
        leaf("hierarchy"),
    );
    let panel = |tree: &UiTree| -> Vec<String> {
        tree.widgets
            .iter()
            .map(|w| w.path.clone())
            .filter(|p| p.starts_with("dock/inspector/") || p.starts_with("dock/tabs/"))
            .collect()
    };
    let before = dock_tree(&mut h, side_by_side);
    let after = dock_tree(&mut h, moved);

    assert!(before.find("dock/inspector/Transform/Reset").is_ok());
    assert!(before.find("dock/tabs/inspector").is_ok());
    assert!(before.find("dock/split/viewport:0+inspector").is_ok());
    let mut names = (panel(&before), panel(&after));
    names.0.sort();
    names.1.sort();
    assert_eq!(names.0, names.1);
    // The widget itself did move.
    let reset = |tree: &UiTree| {
        tree.find("dock/inspector/Transform/Reset")
            .expect("reset")
            .center()
    };
    assert_ne!(reset(&before), reset(&after));
    for tree in [&before, &after] {
        assert_eq!(tree.duplicates(), Vec::<&str>::new());
        assert_eq!(tree.unnamed().count(), 0);
        assert_eq!(tree.problems, Vec::<String>::new());
    }
}

/// A dock with the host's half of a tab carry: the tab the dock reported
/// torn off is fed back as an [`ExternalDrag`] until it docks.
struct CarryDock {
    root: DockNode,
    state: DockState,
    carried: Option<String>,
}

impl CarryDock {
    fn frame(&mut self, h: &mut common::Harness, events: Vec<Event>) -> UiTree {
        let screen = h.screen_rect();
        h.frame(events, |ui| {
            let input = &ui.ctx().input;
            let ext = self.carried.as_ref().map(|tab| ExternalDrag {
                tab_id: tab.clone(),
                pointer: input.pointer_pos.unwrap_or(Pos2::new(-1e4, -1e4)),
                grab: Vec2::ZERO,
                released: input.pointer_released,
                force: false,
                ghost: true,
            });
            let response = DockArea::new(&mut self.root, &mut self.state)
                .external_drag(ext)
                .show_in(ui, screen, |ui, tab| {
                    ui.button(format!("Refresh {tab}"));
                });
            if let Some(torn) = response.detached {
                self.carried = Some(torn.tab);
            } else if response.docked {
                self.carried = None;
            }
        });
        h.ctx.ui_tree().expect("recording is on").clone()
    }
}

/// Dropped on the edge of a maximized leaf, a tab would lie beside it, where
/// nothing is shown. In its strip it joins it.
#[test]
fn a_tab_dropped_beside_a_maximized_leaf_brings_the_others_back() {
    let mut h = harness_or_skip!([900, 600]);
    h.ctx.record_ui_tree(true);
    for (target, stays) in [
        ("dock/drop/scene/east", false),
        ("dock/drop/scene/tabs", true),
    ] {
        let leaf = |tab: &str| DockNode::leaf(tab.to_string());
        let mut dock = CarryDock {
            root: DockNode::split_h(0.3, leaf("hierarchy"), leaf("scene")),
            state: DockState::default(),
            carried: Some("inspector".to_string()),
        };
        dock.state.maximized = Some("scene".to_string());
        // The button that carries it went down before.
        dock.frame(&mut h, common::click(Pos2::new(450.0, 300.0)));
        let carrying = dock.frame(&mut h, Vec::new());
        let at = carrying.find(target).expect(target).center();
        dock.frame(&mut h, vec![Event::PointerMoved(at)]);
        dock.frame(&mut h, common::release(at));
        assert_eq!(dock.carried, None, "{target}");
        assert!(dock.root.contains_tab("inspector"), "{target}");
        assert_eq!(dock.state.maximized.is_some(), stays, "{target}");
    }
}

/// However quick the click on the other tab was: the field is drawn without the keyboard
/// before its panel goes.
#[test]
fn a_panel_takes_what_was_typed_before_another_tab_is_in_front() {
    let mut h = harness_or_skip!([400, 300]);
    h.ctx.record_ui_tree(true);
    let mut root = DockNode::tabs(["one", "two"].map(String::from));
    let (mut state, mut value, mut name) = (DockState::default(), 3.0f32, String::new());
    let mut run = |h: &mut common::Harness, events: Vec<Event>| {
        let screen = h.screen_rect();
        for frame in 0..8 {
            let events = if frame == 0 {
                events.clone()
            } else {
                Vec::new()
            };
            h.frame(events, |ui| {
                DockArea::new(&mut root, &mut state).show_in(ui, screen, |ui, tab| {
                    ui.name_next("field");
                    match tab {
                        "one" => DragValue::new(&mut value).width(120.0).show(ui),
                        _ => TextEdit::new(&mut name).width(120.0).show(ui),
                    };
                });
            });
        }
        let tree = h.ctx.ui_tree().expect("recording is on").clone();
        (value, name.clone(), tree)
    };
    let (_, _, tree) = run(&mut h, Vec::new());
    let click = |path: &str| {
        let at = tree.find(path).expect(path).center();
        [common::click(at), common::release(at)].concat()
    };
    let text = |text: &str| vec![Event::Text(text.into())];
    let tab = vec![Event::Key {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::empty(),
    }];
    // Tab goes to the tabs, and once more to what is in front by then.
    let batch = [
        click("dock/one/field"),
        text("7"),
        click("dock/tabs/two"),
        tab.clone(),
        tab,
        text("x"),
    ];
    let (value, name, _) = run(&mut h, batch.concat());
    assert_eq!((value, name.as_str()), (7.0, "x"));
}

/// While a tab is carried, every leaf's drop targets are widgets, and a
/// release on one docks the tab there.
#[test]
fn a_carried_tab_is_dropped_on_a_target_by_name() {
    let mut h = harness_or_skip!([900, 600]);
    h.ctx.record_ui_tree(true);
    let leaf = |tab: &str| DockNode::leaf(tab.to_string());
    let mut dock = CarryDock {
        // The bottom strip is 60 px tall: too small for all of its compass.
        root: DockNode::split_h(
            0.3,
            leaf("hierarchy"),
            DockNode::split_v(
                0.9,
                leaf("inspector"),
                DockNode::tabs(["console".to_string(), "profiler".to_string()]),
            ),
        ),
        state: DockState::default(),
        carried: None,
    };
    let targets = |tree: &UiTree| -> Vec<String> {
        let all = tree.widgets.iter().map(|w| w.path.clone());
        all.filter(|path| is_drop_target(path)).collect()
    };
    let at = |tree: &UiTree, path: &str| tree.find(path).expect(path).center();

    let rest = dock.frame(&mut h, Vec::new());
    assert_eq!(targets(&rest), Vec::<String>::new(), "nothing is carried");

    // Press the tab and leave its bar: the dock tears it off.
    dock.frame(&mut h, common::click(at(&rest, "dock/tabs/profiler")));
    let away = at(&rest, "dock/hierarchy/Refresh hierarchy");
    let torn = dock.frame(&mut h, vec![Event::PointerMoved(away)]);
    assert_eq!(dock.carried.as_deref(), Some("profiler"));
    assert_eq!(
        targets(&torn),
        Vec::<String>::new(),
        "not until the next frame"
    );

    let carrying = dock.frame(&mut h, Vec::new());
    for leaf in ["hierarchy", "inspector"] {
        for zone in ["tabs", "center", "north", "south", "east", "west"] {
            assert!(carrying.find(&format!("dock/drop/{leaf}/{zone}")).is_ok());
        }
    }
    // In the strip, the north button lies in the tab bar, where a release
    // docks as a tab: it is not a target. What is left of the others is.
    assert!(carrying.find("dock/drop/console/tabs").is_ok());
    assert!(carrying.find("dock/drop/console/center").is_ok());
    assert!(matches!(
        carrying.find("dock/drop/console/north"),
        Err(Lookup::Missing { .. })
    ));
    // The carried panel is drawn under the pointer, as a ghost.
    assert!(
        carrying
            .find("dock/ghost/profiler/Refresh profiler")
            .is_ok()
    );
    assert!(carrying.find("dock/profiler/Refresh profiler").is_err());
    assert_eq!(carrying.duplicates(), Vec::<&str>::new());
    assert_eq!(carrying.problems, Vec::<String>::new());

    // Drop it under the Inspector.
    let south = at(&carrying, "dock/drop/inspector/south");
    dock.frame(&mut h, vec![Event::PointerMoved(south)]);
    let dropped = dock.frame(&mut h, common::release(south));
    assert_eq!(dock.carried, None, "it docked");
    assert_eq!(targets(&dropped), Vec::<String>::new(), "the carry is over");
    let after = dock.frame(&mut h, Vec::new());
    assert!(after.find("dock/split/inspector+profiler").is_ok());
    assert!(after.find("dock/profiler/Refresh profiler").is_ok());
    assert!(after.find("dock/ghost/profiler/Refresh profiler").is_err());
}

/// The strip's tabs are in the row the host gives, take part in a carry there
/// like any tab bar, and the strip is still a place to drop on when its only
/// tab is the one that is carried.
#[test]
fn a_strip_has_its_tabs_in_a_row_of_its_own() {
    let mut h = harness_or_skip!([900, 600]);
    h.ctx.record_ui_tree(true);
    let screen = h.screen_rect();
    let row = Rect::from_min_max(screen.min, Pos2::new(screen.max.x, 30.0));
    let below = Rect::from_min_max(Pos2::new(0.0, 60.0), screen.max);
    let mut strip = Leaf::new(vec!["doc".to_string()], 0);
    strip.strip = true;
    let mut root = DockNode::split_h(0.3, DockNode::leaf("panel"), DockNode::Leaf(strip));
    let mut state = DockState::default();
    let mut frame = |events: Vec<Event>, carried: Option<&str>| -> (UiTree, DockResponse) {
        let mut response = DockResponse::default();
        h.frame(events, |ui| {
            let input = &ui.ctx().input;
            let ext = carried.map(|tab| ExternalDrag {
                tab_id: tab.to_string(),
                pointer: input.pointer_pos.unwrap_or(Pos2::new(-1e4, -1e4)),
                grab: Vec2::ZERO,
                released: input.pointer_released,
                force: false,
                ghost: false,
            });
            response = DockArea::new(&mut root, &mut state)
                .strip(row)
                .can_join(&|tab, first| (tab == "doc") == (first != Some("panel")))
                .external_drag(ext)
                .show_in(ui, below, |ui, tab| {
                    ui.button(format!("Refresh {tab}"));
                });
        });
        (h.ctx.ui_tree().expect("recording is on").clone(), response)
    };
    let find = |tree: &UiTree, path: &str| tree.find(path).map(|w| (w.rect, w.center()));

    let (tree, response) = frame(Vec::new(), None);
    let (tab, tab_center) = find(&tree, "dock/tabs/doc").expect("the tab");
    assert!(row.contains(tab_center) && tab.min.x < 10.0, "{tab:?}");
    // The panel under it has the room of the tab bar; the other one does not.
    let (doc, _) = find(&tree, "dock/doc/Refresh doc").expect("its panel");
    let (panel, away) = find(&tree, "dock/panel/Refresh panel").expect("the panel");
    assert!(doc.min.y < panel.min.y - 10.0, "{doc:?} {panel:?}");
    let slots = response.tab_bar_slots;
    assert_eq!(slots.iter().filter(|s| s.strip).count(), 1);

    // A whole click is no drag, wherever the pointer goes after it. Nor is a way so quick
    // that the button is up at its end: nobody would be there to drop the tab.
    let click = [common::click(tab_center), common::release(tab_center)].concat();
    let quick = [vec![Event::PointerMoved(away)], common::release(away)].concat();
    for events in [
        click,
        vec![Event::PointerMoved(away)],
        Vec::new(),
        common::click(tab_center),
        quick,
        Vec::new(),
    ] {
        let (_, response) = frame(events, None);
        assert!(response.detached.is_none());
    }

    // Moved along the row, it stays; off the row, it is torn off.
    frame(common::click(tab_center), None);
    let along = Pos2::new(700.0, 15.0);
    let (_, response) = frame(vec![Event::PointerMoved(along)], None);
    assert!(response.detached.is_none());
    let (_, response) = frame(vec![Event::PointerMoved(away)], None);
    assert!(response.detached.is_some_and(|d| d.tab == "doc"));

    let (tree, _) = frame(Vec::new(), Some("doc"));
    assert!(tree.find("dock/drop/strip/center").is_ok());
    assert!(tree.find("dock/drop/panel/east").is_ok());
    for zone in ["tabs", "center"] {
        assert!(tree.find(&format!("dock/drop/panel/{zone}")).is_err());
    }
    let (_, target) = find(&tree, "dock/drop/strip/tabs").expect("the row");
    frame(vec![Event::PointerMoved(target)], Some("doc"));
    let (_, response) = frame(common::release(target), Some("doc"));
    assert!(response.docked);
    let (tree, _) = frame(Vec::new(), None);
    assert_eq!(find(&tree, "dock/tabs/doc").expect("back").0, tab);
    assert!(tree.find("dock/split/panel+doc").is_ok(), "in its place");
}

/// A hidden tab bar is no drop target: in a leaf this low it would cover the
/// north button, which is all there is to see.
#[test]
fn a_hidden_tab_bar_takes_no_drops() {
    let mut h = harness_or_skip!([900, 600]);
    h.ctx.record_ui_tree(true);
    let mut dock = CarryDock {
        root: DockNode::split_v(1.0 / 6.0, DockNode::leaf("low"), DockNode::leaf("rest")),
        state: DockState::default(),
        carried: Some("carried".to_string()),
    };
    dock.root.set_tabs_hidden("low", true);
    let tree = dock.frame(&mut h, vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    assert!(tree.find("dock/drop/low/tabs").is_err());
    let north = tree.find("dock/drop/low/north").expect("shown").center();
    assert!(north.y < 28.0, "{north:?}");
    dock.frame(&mut h, common::click(north));
    dock.frame(&mut h, common::release(north));
    assert_eq!(dock.carried, None, "it docked");
    let tree = dock.frame(&mut h, Vec::new());
    assert!(tree.find("dock/split/carried+low").is_ok());
}

#[test]
fn a_click_point_is_refused_for_a_widget_a_click_cannot_reach() {
    let mut h = harness_or_skip!([400, 300]);
    assert_eq!(h.ctx.widget_point("Save"), Err(Lookup::NotRecording));
    h.ctx.record_ui_tree(true);
    let mut build = |ui: &mut Ui| {
        ui.button("Save");
        ui.button("Remove");
        ui.button("Remove");
        ui.scroll_area(40.0, |ui| {
            for i in 0..20 {
                ui.button(format!("Item {i}"));
            }
        });
        // A window over the first button.
        Window::new("Over")
            .default_pos(Pos2::new(0.0, 0.0))
            .default_size(Vec2::new(200.0, 120.0))
            .show(ui, |ui| {
                ui.button("Inside");
            });
    };
    h.run_frames(3, &mut build);
    let point = |path: &str| h.ctx.widget_point(path);

    let inside = point("Over/Inside").expect("a widget in the top window");
    assert_eq!(
        Ok(inside),
        h.ctx
            .ui_tree()
            .expect("on")
            .find("Over/Inside")
            .map(|w| w.center())
    );
    assert_eq!(point("Save"), Err(Lookup::Covered));
    assert_eq!(point("Item 19"), Err(Lookup::OutOfView));
    assert_eq!(point("Remove"), Err(Lookup::Ambiguous { count: 2 }));
    assert_eq!(
        point("Over/Outside").map_err(|why| why.to_string()),
        Err("no such widget; nearest: Over, Over/Inside, Over/collapse".into())
    );
}

/// A container holds its contents under its own path, whether that came
/// from a given name or from the field it is the value of.
#[test]
fn a_container_holds_its_contents_under_its_own_path() {
    let mut h = harness_or_skip!([400, 300]);
    let tree = tree_of(&mut h, |ui| {
        ui.name_next("transform");
        CollapsingHeader::new("Transform (local)")
            .default_open(true)
            .show(ui, |ui| {
                ui.button("Reset");
            });
        ui.named_field("Mode", |ui| {
            ComboBox::new("").show_ui(ui, |_| {});
        });
        ui.button("After");
    });
    assert_eq!(
        kinds(&tree),
        [
            ("transform", WidgetKind::Header),
            ("transform/Reset", WidgetKind::Button),
            ("Mode", WidgetKind::ComboBox),
            ("After", WidgetKind::Button),
        ]
    );
    assert_eq!(tree.problems, Vec::<String>::new());
}

/// A combo box has an id source where other widgets have a label. As the
/// value of a field it is the field, and its options are under it; given a
/// name, it has that; on its own, the id source is all there is to call it.
#[test]
fn a_combo_box_in_a_field_takes_the_field_name() {
    let mut h = harness_or_skip!([400, 300]);
    let mut shape = 0u8;
    let tree = tree_of(&mut h, |ui| {
        ui.named_field("Shape", |ui| {
            ComboBox::new("collider_shape")
                .selected_text("Box")
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut shape, 0, "Box");
                });
        });
        ComboBox::new("layer")
            .selected_text("Default")
            .show_ui(ui, |_| {});
        ui.name_next("material");
        ComboBox::new("slot_Id(1234)")
            .selected_text("None")
            .show_ui(ui, |_| {});
    });
    assert_eq!(
        kinds(&tree),
        [
            ("Shape", WidgetKind::ComboBox),
            ("layer", WidgetKind::ComboBox),
            ("material", WidgetKind::ComboBox)
        ]
    );
    // An id source that names nothing is not in the tree at all.
    let texts: Vec<&str> = tree.widgets.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["", "layer", ""]);
    assert_eq!(tree.problems, Vec::<String>::new());
}

/// A colour field is its swatch: the widget a script clicks to open the
/// picker, whose controls are then named under it.
#[test]
fn a_color_field_is_its_swatch() {
    let mut h = harness_or_skip!([600, 500]);
    h.ctx.record_ui_tree(true);
    let mut color = Color::rgb(1.0, 0.0, 0.0);
    let mut saved = Vec::new();
    let mut build = |ui: &mut Ui| {
        ui.named_field("Tint", |ui| {
            ColorPicker::new("tint", &mut color)
                .swatches(&mut saved)
                .show(ui);
        });
    };
    h.run_frames(2, &mut build);
    let swatch = h
        .ctx
        .ui_tree()
        .expect("on")
        .find("Tint")
        .expect("the swatch")
        .clone();
    assert_eq!(swatch.kind, WidgetKind::Button);
    assert!(
        swatch
            .value
            .as_deref()
            .is_some_and(|hex| hex.starts_with('#'))
    );

    h.frame(common::click(swatch.center()), &mut build);
    h.frame(common::release(swatch.center()), &mut build);
    h.run_frames(2, &mut build);
    let tree = h.ctx.ui_tree().expect("on");
    assert!(tree.find("Tint/hue").is_ok(), "{:?}", kinds(tree));
    for field in ["Tint/r", "Tint/g", "Tint/b", "Tint/hex"] {
        assert!(tree.find(field).is_ok(), "{field}: {:?}", kinds(tree));
    }
    assert_eq!(tree.unnamed().count(), 0, "{:?}", kinds(tree));
    assert!(tree.find("Tint/saturation").is_ok());

    // The other numbers of the same color.
    let mut click = |h: &mut common::Harness, name: &str| {
        let at = h
            .ctx
            .ui_tree()
            .expect("on")
            .find(name)
            .expect(name)
            .center();
        h.frame(common::click(at), &mut build);
        h.frame(common::release(at), &mut build);
        h.run_frames(2, &mut build);
        let tree = h.ctx.ui_tree().expect("on");
        tree.find("Tint").expect("the swatch").value.clone()
    };
    click(&mut h, "Tint/HSV");
    let tree = h.ctx.ui_tree().expect("on");
    for field in ["Tint/h", "Tint/s", "Tint/v"] {
        assert!(tree.find(field).is_ok(), "{field}: {:?}", kinds(tree));
    }
    // Another color, and back to the one that it had when the picker opened.
    let other = click(&mut h, "Tint/saturation");
    assert_ne!(other, swatch.value);
    click(&mut h, "Tint/save swatch");
    assert_eq!(click(&mut h, "Tint/before"), swatch.value);
    assert_eq!(click(&mut h, "Tint/swatch0"), other);
}

#[test]
fn dialog_keeps_its_top_until_it_runs_out_of_room() {
    let mut h = harness_or_skip!([600, 500]);
    let mut size = |height| {
        let mut rect = Rect::ZERO;
        h.run_frames(3, |ui| {
            rect = Window::new("Build")
                .anchor_dialog()
                .auto_size(true)
                .show(ui, |ui| ui.add_space(height))
                .expect("open")
                .rect;
        });
        rect
    };
    let initial = size(100.0);
    assert!((initial.center().y - 250.0).abs() <= 0.5);
    assert_eq!(size(180.0).min.y, initial.min.y);
    assert_eq!(size(80.0).min.y, initial.min.y);
    let tall = size(400.0);
    assert_eq!(tall.max.y, 500.0);
    assert_eq!(size(100.0).min.y, tall.min.y);
}
