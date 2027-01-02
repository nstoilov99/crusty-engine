//! Editor extension points (Task 39.8 D6): plugin panels and settings pages.
//!
//! A minimal open seam, deliberately **not** a panel-system rewrite — Task
//! 45.5 restructures editor code later and this must not pre-empt it.
//!
//! ## Why a per-frame context struct rather than `&mut App`
//!
//! Both dispatch sites (`app.rs`: the docked `DockArea::show_in` closure and
//! the floating `fw.frame` closure) run *inside* closures where `App` has
//! already been split into ~25 disjoint field borrows — `world`, `sel`,
//! `hierarchy`, `inspector`, … . There is no `&mut App` to hand a panel, and
//! reassembling one would mean un-splitting those borrows, i.e. exactly the
//! "threading half of `App` through" that the plan's risk §6.2 warns against.
//!
//! So panels get a narrow [`PluginPanelCtx`] built at the dispatch site — the
//! same shape every existing panel already uses (`ConsolePanelCtx`,
//! `HierarchyPanelCtx`, …) and the same shape as Checkpoint #6's
//! `PassContext`. The trait stays object-safe, which is also what tier 2
//! needs.

use crusty_gui::context::Ui;
use crusty_gui::math::Rect;

use crate::engine::ecs::resources::{PlayMode, Resources};
use crate::engine::ecs::{ComponentRegistry, Entity, SceneView};
use crate::engine::editor::project_config::ProjectConfig;
use crate::engine::editor::{Edits, Targets};

/// What a plugin panel may touch, assembled fresh each frame at the dispatch
/// site. Adding a field later is additive; nothing here is a god-object.
pub struct PluginPanelCtx<'a> {
    /// To look at. It cannot be written to: that would go past undo.
    pub scene: SceneView<'a>,
    pub registry: &'a ComponentRegistry,
    /// What the user changes, as [`objects`](Self::objects) makes it. While the game runs
    /// the scene is not edited, and nothing is done with it.
    pub edits: &'a mut Edits,
    pub resources: &'a mut Resources,
    pub play_mode: PlayMode,
}

impl<'a> PluginPanelCtx<'a> {
    /// Edits these together: as one entry of the undo history.
    pub fn objects<'b>(&self, entities: &'b [Entity]) -> Targets<'b>
    where
        'a: 'b,
    {
        Targets {
            scene: self.scene,
            registry: self.registry,
            entities,
        }
    }
}

/// A panel contributed by a plugin. The implementor *is* the panel's state.
pub trait PluginPanel: Send + Sync {
    /// Draw into `rect`. Called from both the docked and the floating host.
    fn draw(&mut self, ui: &mut Ui, rect: Rect, ctx: &mut PluginPanelCtx<'_>);
}

/// Produces a panel instance. A factory rather than a value so tier 2 (and a
/// future per-window panel state) has somewhere to hook in.
pub type PluginPanelFactory = Box<dyn Fn() -> Box<dyn PluginPanel> + Send + Sync>;

/// What a plugin settings page may touch.
///
/// `project` is the live [`ProjectConfig`] the Project Settings window is
/// editing — dirty tracking and Ctrl+S are the window's job, exactly as for
/// built-in rows. This is also what lets P6 build the Plugin Manager as a
/// settings page that edits `project.plugins`.
pub struct PluginSettingsCtx<'a> {
    pub project: &'a mut ProjectConfig,
}

/// A Project Settings page contributed by a plugin.
pub trait PluginSettingsPage: Send + Sync {
    fn draw(&mut self, ui: &mut Ui, ctx: &mut PluginSettingsCtx<'_>);
}

pub type PluginSettingsFactory = Box<dyn Fn() -> Box<dyn PluginSettingsPage> + Send + Sync>;

/// A live panel, owned by `PluginSet` after its plugin's stage was committed.
pub struct PluginPanelEntry {
    /// Which plugin registered it — the manager groups by this, and disabling
    /// the plugin removes the entry.
    pub plugin_id: String,
    /// Panel id; the dock tab is `plugin:<id>`.
    pub id: String,
    pub title: String,
    pub panel: Box<dyn PluginPanel>,
    pub edits: Edits,
}

impl PluginPanelEntry {
    /// The dock tab id this panel answers to.
    pub fn tab_id(&self) -> String {
        format!("plugin:{}", self.id)
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        scene: SceneView<'_>,
        registry: &ComponentRegistry,
        resources: &mut Resources,
        play_mode: PlayMode,
    ) {
        let mut ctx = PluginPanelCtx {
            scene,
            registry,
            edits: &mut self.edits,
            resources,
            play_mode,
        };
        self.panel.draw(ui, rect, &mut ctx);
        self.edits.after_drawing(ui);
    }
}

/// A live settings page, owned by `PluginSet`.
pub struct PluginSettingsEntry {
    pub plugin_id: String,
    pub id: String,
    pub title: String,
    pub page: Box<dyn PluginSettingsPage>,
}

#[cfg(test)]
mod tests {
    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Modifiers, MouseButton, RawInput};
    use crusty_gui::math::{Pos2, Vec2};
    use crusty_gui::text::TextRenderer;
    use crusty_gui::widgets::DragValue;
    use schema::{Data, Step};

    use super::*;
    use crate::engine::ecs::components::{Camera, EntityGuid, Name};
    use crate::engine::editor::document::{Roots, SceneDocument};
    use crate::engine::editor::CommandHistory;
    use crate::engine::rendering::GpuContext;

    /// Turns the field of view of a camera.
    struct Zoom(Entity);

    impl PluginPanel for Zoom {
        fn draw(&mut self, ui: &mut Ui, _: Rect, ctx: &mut PluginPanelCtx<'_>) {
            let old = ctx.scene.get::<&Camera>(self.0).expect("there").fov;
            let mut now = old;
            DragValue::new(&mut now).width(100.0).show(ui);
            if now != old {
                let objects = [self.0];
                let path = vec![Step::Field("fov".into())];
                let edit = ctx.objects(&objects);
                let edit = edit.set("Camera", path, Some(now.to_value()));
                ctx.edits.extend(edit);
            }
        }
    }

    /// As the editor does it. A drag in a panel of a plugin is one entry, like one in the
    /// panels of the engine.
    #[test]
    fn what_a_panel_edits_can_be_undone() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut text = TextRenderer::new(gpu.device.clone(), [1024, 1024]);
        let (mut ctx, mut time) = (Context::new(), 0.0);
        let registry = ComponentRegistry::engine();
        let mut world = hecs::World::new();
        let camera = (Name::new("eye"), EntityGuid::new(), Camera::default());
        let camera = world.spawn(camera);
        let (mut roots, mut history) = (Roots::new(vec![camera]), CommandHistory::new(10));
        let mut resources = Resources::new();
        let mut entry = PluginPanelEntry {
            plugin_id: "test".into(),
            id: "zoom".into(),
            title: "Zoom".into(),
            panel: Box::new(Zoom(camera)),
            edits: Edits::default(),
        };
        let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 100.0));
        let at = |x: f32| Pos2::new(x, 20.0);
        let button = |x, pressed| Event::PointerButton {
            pos: at(x),
            button: MouseButton::Primary,
            pressed,
            modifiers: Modifiers::empty(),
        };
        let moves = (0..10).map(|step| vec![Event::PointerMoved(at(20.0 + step as f32 * 5.0))]);
        let mut frames = vec![vec![], vec![button(20.0, true)]];
        frames.extend(moves);
        frames.extend([vec![button(65.0, false)], vec![]]);
        let old = Camera::default().fov;
        for events in frames {
            time += 1.0 / 60.0;
            ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events,
            });
            ctx.run_root(&mut text, screen_rect, |ui| {
                let scene = SceneView::new(&world);
                let mode = PlayMode::Edit;
                entry.draw(ui, screen_rect, scene, &registry, &mut resources, mode);
            });
            ctx.end_frame();
            let mut doc = SceneDocument {
                world: &mut world,
                roots: &mut roots,
                registry: &registry,
                files: &crate::engine::assets::asset_source::AssetFiles::game(),
                path: "",
            };
            for edit in entry.edits.take().0 {
                history.edit(edit, &mut doc).expect("it can be done");
            }
            if !entry.edits.take_held() {
                history.finish();
            }
        }
        assert_eq!(history.take_ended(), ["Set Field of view of eye"]);
        let fov = |world: &hecs::World| world.get::<&Camera>(camera).expect("there").fov;
        assert!(fov(&world) > old);
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &crate::engine::assets::asset_source::AssetFiles::game(),
            path: "",
        };
        history.undo(&mut doc).expect("undone");
        assert!(!history.can_undo());
        assert_eq!(fov(&world), old);
    }
}
