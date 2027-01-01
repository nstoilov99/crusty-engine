//! Save, Undo, Redo and Delete in the tab of a document, in the dock and in a window of its
//! own. Whose a press is says [`Keymap::take_keys`]; here is what the host does for it: it
//! takes them before the panels are drawn, and does them after.

use super::*;
use rust_engine::engine::editor::graph_editor::GraphEditorState;
use rust_engine::engine::editor::graph_editor_crusty::graph_has_keys;
use rust_engine::engine::editor::keymap::{taken_keys, Action, Context, Keymap, KEYS_OF_DOCUMENTS};
use rust_engine::engine::gui::crusty::Context as CContext;

/// Of a document all of them. Another panel has only Save, which is that of what it shows.
fn keys_of(tab: &str) -> &'static [Action] {
    let kind = dock_crusty::parse_tab(tab).and_then(|tab| tab.to_window_kind());
    match kind {
        None | Some((SecondaryWindowKind::Plugin, _)) => &[Action::SAVE],
        Some(_) => &KEYS_OF_DOCUMENTS,
    }
}

/// For the document that has the keys of the main window. `is_free`: nothing over the panels
/// has them.
pub(super) fn take_in_dock(gui: &mut CContext, keymap: &Keymap, owner: &KeyOwner, is_free: bool) {
    let KeyOwner::Document(tab) = owner else {
        return;
    };
    if is_free {
        let context = match tab.starts_with("graph:") {
            true => Context::Canvas,
            false => Context::Global,
        };
        keymap.take_keys(gui, context, keys_of(tab));
    }
}

/// For the tab of a float window, which has the keyboard to itself. `graph`: the one in it.
pub(super) fn take_in_float(
    gui: &mut CContext,
    keymap: &Keymap,
    tab: &str,
    graph: Option<&GraphEditorState>,
) {
    let (context, is_free) = match graph {
        Some(graph) => (Context::Canvas, graph_has_keys(gui, graph)),
        None => (Context::Global, !gui.input_blocked_by_modal()),
    };
    if is_free {
        keymap.take_keys(gui, context, keys_of(tab));
    }
}

impl App {
    /// Undo, Redo, Delete and the like in the document of the tab `id`. What it has nothing
    /// for does nothing.
    pub(super) fn edit_document(&mut self, id: &str, action: EditorAction) {
        let tab = dock_crusty::parse_tab(id);
        let Some((kind, key)) = tab.and_then(|tab| tab.to_window_kind()) else {
            return;
        };
        match kind {
            SecondaryWindowKind::Graph => self.graph_edit(&key, action),
            SecondaryWindowKind::Curve => self.curve_edit(&key, action),
            SecondaryWindowKind::BlendSpace => self.blend_space_edit(&key, action),
            SecondaryWindowKind::Table => self.table_edit(&key, action),
            SecondaryWindowKind::Mesh => {
                let mesh = self.editor.scene.mesh_editors.get_mut(&key);
                match (mesh, action) {
                    (Some(mesh), EditorAction::Undo) => mesh.undo(),
                    (Some(mesh), EditorAction::Redo) => mesh.redo(),
                    _ => {}
                }
            }
            SecondaryWindowKind::Asset(kind) => {
                if let Some(doc) = self.editor.scene.asset_docs.open.get_mut(&(kind, key)) {
                    doc.edit(action);
                }
            }
            SecondaryWindowKind::Plugin => {}
        }
    }

    /// Does what [`take_in_float`] took. After all float windows are drawn.
    pub(super) fn do_keys_of_floats(&mut self) {
        let mut taken = Vec::new();
        for float in self.crusty_floats.values_mut() {
            let keys = taken_keys(float.gui.context_mut());
            let mut tabs = Vec::new();
            float.tree.collect_tabs(&mut tabs);
            let focused = float.state.focused_tab.as_ref();
            // Before any click it is the one that is there.
            let tab = focused.filter(|tab| tabs.contains(tab)).or(tabs.first());
            if let Some(tab) = tab {
                taken.extend(keys.into_iter().map(|(_, action)| (tab.clone(), action)));
            }
        }
        // The one that the panels beside a graph show.
        let graph = self.focused_graph_key().map(|key| format!("graph:{key}"));
        for (tab, action) in taken {
            match action {
                Action::SAVE => {
                    let document = match dock_crusty::is_document_id(&tab) {
                        true => Some(&*tab),
                        false => graph.as_deref(),
                    };
                    let target = self.save_target(dock_crusty::key_owner(Some(&tab), document));
                    self.after_typing(AfterTyping::Save(target));
                }
                Action::UNDO => self.edit_document(&tab, EditorAction::Undo),
                Action::REDO => self.edit_document(&tab, EditorAction::Redo),
                _ => self.edit_document(&tab, EditorAction::Delete),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::editor::keymap::Chord;
    use rust_engine::engine::gui::crusty::{Key, KeyPress};

    /// What is taken of one press, and whether the panel sees it too.
    fn press(chord: Chord, take: impl FnOnce(&mut CContext)) -> (Vec<Action>, bool) {
        let mut gui = CContext::new();
        gui.input.key_presses = vec![KeyPress {
            key: chord.key,
            modifiers: chord.mods,
            repeat: false,
        }];
        take(&mut gui);
        let taken = taken_keys(&mut gui).iter().map(|(_, it)| *it).collect();
        (taken, !gui.input.key_presses.is_empty())
    }

    /// Each kind of document, in the dock and in a window of its own.
    #[test]
    fn a_press_has_one_owner_in_every_document() {
        let (three, m) = (Chord::plain(Key::Char('3')), Chord::plain(Key::Char('m')));
        let mut keymap = Keymap::default();
        keymap.set_chords(Action::SAVE, vec![three]);
        keymap.set_chords(Action::UNDO, vec![m]);
        for tab in [
            "graph:a.graph",
            "curve:a.curve",
            "blendspace:a.blendspace",
            "table:a.table",
            "mesh:a.fbx",
            "clip:a.anim",
        ] {
            assert!(dock_crusty::is_document_id(tab), "{tab}");
            let owner = KeyOwner::Document(tab.into());
            for (chord, action) in [(three, Action::SAVE), (m, Action::UNDO)] {
                let docked = press(chord, |gui| take_in_dock(gui, &keymap, &owner, true));
                assert_eq!(docked, (vec![action], false), "{tab}");
                let floats = press(chord, |gui| take_in_float(gui, &keymap, tab, None));
                assert_eq!(floats, (vec![action], false), "{tab}");
            }
            let busy = press(m, |gui| take_in_dock(gui, &keymap, &owner, false));
            assert_eq!(busy, (vec![], true), "{tab}");
        }
        // The Hierarchy has nothing to undo by itself, and the scene is saved from there.
        let taken = |chord| press(chord, |gui| take_in_float(gui, &keymap, "hierarchy", None));
        assert_eq!(taken(three), (vec![Action::SAVE], false));
        assert_eq!(taken(m), (vec![], true));
    }
}
