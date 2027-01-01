//! Pointer and keyboard events in document panels and settings windows.
use super::asset_browser::AssetBrowserPanel;
use super::mesh_editor::MeshEditorData;
use super::mesh_editor_crusty::{mesh_editor_panel, MeshEditorPanelCtx};
use super::settings_crusty::{
    editor_prefs_window, project_settings_window, ProjectCtx, SettingsState,
};
use crate::engine::assets::{asset_source, mesh_import::MaterialSlot};
use crate::engine::rendering::GpuContext;
use crusty_gui::context::{Context, Ui};
use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::TextRenderer;

pub(super) struct Screen<T> {
    pub state: T,
    pub ctx: Context,
    text: TextRenderer,
    assets: AssetBrowserPanel,
    time: f64,
    show: fn(&mut Ui, Rect, &mut T, &mut AssetBrowserPanel),
}

impl<T> Screen<T> {
    pub fn new(state: T, show: fn(&mut Ui, Rect, &mut T, &mut AssetBrowserPanel)) -> Option<Self> {
        asset_source::init_filesystem_if_unset("content".into());
        let gpu = GpuContext::for_tests()?;
        let mut ctx = Context::new();
        ctx.record_ui_tree(true);
        let mut screen = Self {
            state,
            ctx,
            show,
            text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
            assets: AssetBrowserPanel::new("no such folder".into(), None),
            time: 0.0,
        };
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        Some(screen)
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 900.0));
        let modifiers = match events.first() {
            Some(Event::Key { modifiers, .. }) => *modifiers,
            _ => Modifiers::empty(),
        };
        self.ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: self.time,
            predicted_dt: 1.0 / 60.0,
            modifiers,
            events,
        });
        self.ctx.run_root(&mut self.text, screen_rect, |ui| {
            (self.show)(ui, screen_rect, &mut self.state, &mut self.assets);
        });
        self.ctx.end_frame();
    }

    pub fn point(&self, name: &str) -> Pos2 {
        self.ctx
            .widget_point(name)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
    }

    pub fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos,
            button: MouseButton::Primary,
            pressed,
            modifiers: Modifiers::empty(),
        }]);
    }

    pub fn click(&mut self, name: &str) {
        let p = self.point(name);
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, true);
        self.button(p, false);
        self.frame(vec![]);
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .into(),
        );
        self.frame(vec![]);
    }

    pub fn write(&mut self, name: &str, text: &str) {
        self.click(name);
        self.key(Key::Char('a'), Modifiers::CTRL);
        self.frame(vec![Event::Text(text.into())]);
        assert!(self.ctx.text_focused());
    }
}

fn settings(prefs: bool) -> Option<Screen<SettingsState>> {
    let mut state = SettingsState::new(
        Default::default(),
        Default::default(),
        Ok(crate::engine::input::enhanced_action::InputActionSet::new()),
        Default::default(),
    );
    state.prefs.play.mode = super::play_settings::NetPlayMode::Client;
    state.prefs_open = prefs;
    state.project_open = !prefs;
    Screen::new(state, |ui, _, state, assets| {
        let mut keymap = Default::default();
        editor_prefs_window(ui, state, &mut keymap, &Default::default());
        project_settings_window(
            ui,
            state,
            ProjectCtx {
                plugin_pages: &mut [],
                plugins: &Default::default(),
                keymap: &keymap,
                assets,
                icons: &Default::default(),
            },
        );
    })
}

#[test]
fn typing_keeps_undo() {
    for prefs in [false, true] {
        let Some(mut screen) = settings(prefs) else {
            return;
        };
        let field = if prefs {
            screen.write("Editor Preferences/search", "Module name");
            screen.key(Key::Enter, Modifiers::empty());
            "Editor Preferences/Module name"
        } else {
            "Project Settings/Name"
        };
        let read = |s: &SettingsState| {
            if prefs {
                s.prefs.play.module.clone()
            } else {
                s.project.name.clone()
            }
        };
        screen.write(field, "first");
        screen.key(Key::Enter, Modifiers::empty());
        screen.write(field, "second");
        assert_eq!(read(&screen.state), "second");
        screen.key(Key::Char('z'), Modifiers::CTRL);
        assert_eq!(read(&screen.state), "second");
        screen.click(if prefs {
            "Editor Preferences/Undo"
        } else {
            "Project Settings/Undo"
        });
        assert_eq!(read(&screen.state), "first");
        screen.click(if prefs {
            "Editor Preferences/Redo"
        } else {
            "Project Settings/Redo"
        });
        assert_eq!(read(&screen.state), "second");
    }
}

#[test]
fn footer_preserves_text() {
    let Some(mut screen) = settings(false) else {
        return;
    };
    let saved = screen.state.project.name.clone();
    screen.write("Project Settings/Name", "first");
    screen.click("Project Settings/Undo");
    assert_eq!(screen.state.project.name, saved);
    screen.click("Project Settings/Redo");
    assert_eq!(screen.state.project.name, "first");
    screen.write("Project Settings/Name", "second");
    screen.click("Project Settings/Revert");
    assert_eq!(screen.state.project.name, saved);
    screen.click("Project Settings/Undo");
    assert_eq!(screen.state.project.name, "second");
}

#[test]
fn mesh_scale_keeps_undo() {
    let mut mesh = MeshEditorData::new("test.fbx".into(), Default::default());
    let mut change = mesh.changes.clone();
    change.settings.scale = 0.4;
    change.slots.push(MaterialSlot {
        name: "Body".into(),
        material_path: String::new(),
    });
    mesh.edit(change);
    let Some(mut screen) = Screen::new(mesh, |ui, rect, data, asset_browser| {
        mesh_editor_panel(
            ui,
            rect,
            MeshEditorPanelCtx {
                data,
                texture: None,
                asset_browser,
                icons: &Default::default(),
                focused: true,
                keymap: Some(&Default::default()),
                float_thumbs: Some(&Default::default()),
            },
        );
    }) else {
        return;
    };
    let field = "Import/Meters per unit";
    screen.write(field, "2");
    screen.key(Key::Char('z'), Modifiers::CTRL);
    assert_eq!(screen.state.changes.slots.len(), 1);
}

/// Undo on another key, and Save on its old one: the host saves, and nothing is undone first.
#[test]
fn a_mesh_window_has_the_keys_of_the_user() {
    use super::keymap::{Action, Chord, Keymap};
    let mut mesh = MeshEditorData::new("test.fbx".into(), Default::default());
    let mut change = mesh.changes.clone();
    change.settings.scale = 0.4;
    mesh.edit(change);
    let Some(mut screen) = Screen::new(mesh, |ui, rect, data, asset_browser| {
        let (z, u) = (Chord::ctrl(Key::Char('z')), Chord::ctrl(Key::Char('u')));
        let mut keymap = Keymap::default();
        keymap.set_chords(Action::UNDO, vec![u]);
        keymap.set_chords(Action::SAVE, vec![z]);
        mesh_editor_panel(
            ui,
            rect,
            MeshEditorPanelCtx {
                data,
                texture: None,
                asset_browser,
                icons: &Default::default(),
                focused: true,
                keymap: Some(&keymap),
                float_thumbs: None,
            },
        );
    }) else {
        return;
    };
    screen.key(Key::Char('z'), Modifiers::CTRL);
    assert_eq!(screen.state.changes.settings.scale, 0.4);
    screen.key(Key::Char('u'), Modifiers::CTRL);
    assert_ne!(screen.state.changes.settings.scale, 0.4);
}

#[test]
fn undo_before_save() {
    use super::input_page::{InputPage, Selected};
    use crate::engine::input::{
        enhanced_action::{InputActionDefinition, InputActionSet},
        value::InputValueType,
    };
    let Some(mut screen) = settings(false) else {
        return;
    };
    let mut set = InputActionSet::new();
    set.add_action("jump", InputActionDefinition::new(InputValueType::Digital));
    screen.state.input = InputPage::new(Ok(set));
    screen
        .state
        .open_project(super::settings_crusty::ProjectPage::Input);
    screen.frame(vec![]);
    screen.write("Project Settings/action/name", "Hop");
    screen.state.input.users = Some(super::input_page::scene::InputUsers {
        open: vec!["Player".into()],
        rename: true,
        ..Default::default()
    });
    screen.key(Key::Enter, Modifiers::empty());
    assert!(screen.state.input.contains(&Selected::Action("hop".into())));
    assert!(screen.state.take_input_rename(false).is_none());
    screen.click("Project Settings/Undo");
    assert!(!screen.state.is_input_file_dirty());
    assert!(!screen.state.input.contains(&Selected::Action("hop".into())));
    assert_eq!(
        screen.state.input.shown(),
        Some(Selected::Action("jump".into()))
    );
    screen.click("Project Settings/Redo");
    assert!(screen.state.input.contains(&Selected::Action("hop".into())));
    screen.click("Project Settings/close");
    assert!(!screen.state.project_open);
    assert!(screen.state.take_input_rename(false).is_none());
}
