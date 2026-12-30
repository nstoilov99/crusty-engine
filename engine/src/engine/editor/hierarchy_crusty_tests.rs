//! The outliner under a pointer.

use std::collections::HashMap;

use crusty_gui::context::Context;
use crusty_gui::input::{Event, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::TextRenderer;
use hecs::{Entity, World};

use super::hierarchy_crusty::{hierarchy_panel, HierarchyPanelCtx};
use super::hierarchy_panel::{HierarchyPanel, ROW_HEIGHT};
use super::keymap::Keymap;
use super::Selection;
use crate::engine::ecs::components::{EntityGuid, Name};
use crate::engine::ecs::hierarchy::set_parent;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::SceneView;
use crate::engine::rendering::GpuContext;

const SIZE: Vec2 = Vec2::new(300.0, 500.0);

struct Screen {
    ctx: Context,
    text: TextRenderer,
    time: f64,
    world: World,
    roots: Vec<Entity>,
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
            roots,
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
            roots: &self.roots,
            selection: &mut self.selection,
            play_mode: PlayMode::Edit,
            icons: &HashMap::new(),
            world_object: None,
            has_keys: true,
            keymap: &Keymap::default(),
        };
        self.ctx.run_root(&mut self.text, screen_rect, |ui| {
            hierarchy_panel(ui, screen_rect, ctx);
        });
        self.ctx.end_frame();
        let tree = self.ctx.ui_tree().unwrap();
        assert_eq!(tree.problems, [""; 0]);
        assert_eq!(tree.duplicates(), [""; 0]);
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
    // What is found is not opened for it.
    screen.panel.search_text = "middle".into();
    assert_eq!(rows(&mut screen), ["Root", "Middle"]);
    screen.panel.search_text = "zzz".into();
    assert_eq!(rows(&mut screen), [""; 0]);
    let tree = screen.ctx.ui_tree().unwrap();
    let says = |it: &&crusty_gui::ui_tree::WidgetNode| it.path.ends_with("nothing_found");
    let text = tree.widgets.iter().find(says).map(|it| it.text.clone());
    assert_eq!(text.as_deref(), Some("No entities match \"zzz\""));
    let clear = tree.widgets.iter().find(|it| it.name() == "clear_search");
    let clear = clear.unwrap().path.clone();
    screen.click(&clear);
    assert_eq!(rows(&mut screen), ["Root", "Other"]);
}
