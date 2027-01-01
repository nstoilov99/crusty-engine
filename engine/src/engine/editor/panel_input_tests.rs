//! Pointer and keyboard events in document panels and settings windows.
use super::asset_browser::AssetBrowserPanel;
use super::command_palette::EditorAction;
use super::curve_editor::{CurveEditorState, TrackRename};
use super::curve_editor_crusty::{curve_editor_panel, CurveEditorPanelCtx};
use super::keymap::{taken_keys, Action, Chord, Context as Keys, Keymap, KEYS_OF_DOCUMENTS};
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

    /// The tab wants to know who has `path` in it, once, and shows what the host finds.
    pub fn asks_who_uses(&mut self, kind: &'static str, path: &str) {
        let of = (kind, path.to_string());
        let has_user = |screen: &Self| {
            let tree = screen.ctx.ui_tree().expect("recorded");
            let mut widgets = tree.widgets.iter();
            widgets.any(|widget| widget.path.ends_with("Used by/a.scene"))
        };
        assert_eq!(self.assets.used_by.take_wanted(), std::slice::from_ref(&of));
        self.frame(vec![]);
        assert_eq!(self.assets.used_by.take_wanted(), []);
        assert!(!has_user(self));
        self.assets.used_by.found(&of, vec!["a.scene".into()]);
        for _ in 0..2 {
            self.frame(vec![]);
        }
        assert!(has_user(self), "{of:?}");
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

/// A document with the keys that a user chose, in the order of the host: the keys that all
/// documents have, the panel, and then what those keys mean.
pub(super) struct Keyed<D> {
    pub doc: D,
    keymap: Keymap,
    pub saves: usize,
}

impl<D> Keyed<D> {
    pub fn new(doc: D, keys: &[(Action, Chord)]) -> Self {
        let mut keymap = Keymap::default();
        for (action, chord) in keys {
            keymap.set_chords(*action, vec![*chord]);
        }
        let saves = 0;
        Self { doc, keymap, saves }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        keys: Keys,
        panel: impl FnOnce(&mut Ui, &mut D, &Keymap),
        edit: impl Fn(&mut D, EditorAction),
    ) {
        let Self { doc, keymap, saves } = self;
        keymap.take_keys(ui.ctx_mut(), keys, &KEYS_OF_DOCUMENTS);
        panel(ui, doc, keymap);
        for (_, action) in taken_keys(ui.ctx_mut()) {
            match action {
                Action::SAVE => *saves += 1,
                Action::UNDO => edit(doc, EditorAction::Undo),
                Action::REDO => edit(doc, EditorAction::Redo),
                _ => edit(doc, EditorAction::Delete),
            }
        }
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

fn mesh_screen(
    mesh: MeshEditorData,
    keys: &[(Action, Chord)],
) -> Option<Screen<Keyed<MeshEditorData>>> {
    Screen::new(Keyed::new(mesh, keys), |ui, rect, tab, asset_browser| {
        let panel = |ui: &mut Ui, data: &mut MeshEditorData, _: &Keymap| {
            let ctx = MeshEditorPanelCtx {
                data,
                texture: None,
                asset_browser,
                icons: &Default::default(),
                focused: true,
                float_thumbs: Some(&Default::default()),
            };
            mesh_editor_panel(ui, rect, ctx)
        };
        tab.show(ui, Keys::Global, panel, |mesh, action| match action {
            EditorAction::Undo => mesh.undo(),
            EditorAction::Redo => mesh.redo(),
            _ => {}
        });
    })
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
    let Some(mut screen) = mesh_screen(mesh, &[]) else {
        return;
    };
    let field = "Import/Meters per unit";
    screen.write(field, "2");
    screen.key(Key::Char('z'), Modifiers::CTRL);
    assert_eq!(screen.state.doc.changes.slots.len(), 1);
}

/// Undo on another key, and Save on its old one: the host saves, and nothing is undone first.
#[test]
fn a_mesh_window_has_the_keys_of_the_user() {
    let mut mesh = MeshEditorData::new("test.fbx".into(), Default::default());
    let mut change = mesh.changes.clone();
    change.settings.scale = 0.4;
    mesh.edit(change);
    let (z, u) = (Chord::ctrl(Key::Char('z')), Chord::ctrl(Key::Char('u')));
    let Some(mut screen) = mesh_screen(mesh, &[(Action::UNDO, u), (Action::SAVE, z)]) else {
        return;
    };
    screen.key(Key::Char('z'), Modifiers::CTRL);
    assert_eq!(screen.state.doc.changes.settings.scale, 0.4);
    assert_eq!(screen.state.saves, 1);
    screen.key(Key::Char('u'), Modifiers::CTRL);
    assert_ne!(screen.state.doc.changes.settings.scale, 0.4);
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

/// With a linear key selected.
fn curve_screen(save: Chord) -> Option<Screen<Keyed<CurveEditorState>>> {
    use curve_asset::{CurveDoc, Interp, Track};
    let mut track = Track::new("lean", "Lean");
    track.keys = [0.0, 1.0]
        .map(|t| curve_asset::Key {
            t,
            value: t,
            interp: Interp::Linear,
            tangent: Default::default(),
        })
        .into();
    let mut doc = CurveDoc::default();
    doc.tracks.push(track);
    let mut state = CurveEditorState::from_doc(doc, "test.curve");
    state.select_only(0);
    let tab = Keyed::new(state, &[(Action::SAVE, save)]);
    Screen::new(tab, |ui, rect, tab, assets| {
        let panel = |ui: &mut Ui, state: &mut CurveEditorState, _: &Keymap| {
            let ctx = CurveEditorPanelCtx {
                state,
                assets,
                icons: &Default::default(),
                focused: true,
                selection_outline: ui.style().palette.text,
            };
            curve_editor_panel(ui, rect, ctx)
        };
        tab.show(ui, Keys::Global, panel, |_, _| {});
    })
}

/// The curve has 3 for the shape of a key.
#[test]
fn a_key_that_saves_a_curve_does_not_change_it_first() {
    let three = Key::Char('3');
    let Some(mut screen) = curve_screen(Chord::plain(three)) else {
        return;
    };
    let before = screen.state.doc.doc.clone();
    screen.key(three, Modifiers::empty());
    assert_eq!(screen.state.saves, 1);
    assert_eq!(screen.state.doc.doc, before);
    // The others are still those of the panel.
    screen.key(Key::Char('1'), Modifiers::empty());
    assert_ne!(screen.state.doc.doc, before);
    assert_eq!(screen.state.saves, 1);
}

/// Save on the key that pastes: in a field it pastes, and the name that is not done yet
/// stays out of the file.
#[test]
fn a_paste_into_a_track_name_saves_nothing() {
    let (v, s) = (Key::Char('v'), Key::Char('s'));
    for (key, saves) in [(v, 0), (s, 1)] {
        let Some(mut screen) = curve_screen(Chord::ctrl(key)) else {
            return;
        };
        screen.state.doc.rename = Some(TrackRename {
            index: 0,
            text: "Lean".into(),
            first_frame: true,
        });
        for _ in 0..2 {
            screen.frame(vec![]);
        }
        assert!(screen.ctx.text_focused());
        screen.key(key, Modifiers::CTRL);
        assert_eq!(screen.state.saves, saves, "{key:?}");
        assert!(screen.state.doc.rename.is_some());
        assert_eq!(screen.state.doc.doc.tracks[0].label, "Lean");
        // Without the field the same key saves.
        screen.state.doc.rename = None;
        screen.frame(vec![]);
        screen.frame(vec![]);
        screen.key(key, Modifiers::CTRL);
        assert_eq!(screen.state.saves, saves + 1, "{key:?}");
    }
}

/// Every kind of tab that says who uses its file asks for the one list, and reads no file
/// while it is drawn. `BlendSpace`: `escape_keeps_preview`.
#[test]
fn a_tab_asks_who_uses_its_file_and_reads_nothing() {
    let save = Chord::ctrl(Key::Char('s'));
    let duck = MeshEditorData::new("models/Duck.glb".into(), Default::default());
    let (Some(mut curve), Some(mut mesh)) = (curve_screen(save), mesh_screen(duck, &[])) else {
        return;
    };
    curve.asks_who_uses("curve", "test.curve");
    mesh.asks_who_uses("mesh", "models/Duck.glb");
}
