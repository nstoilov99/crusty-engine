//! Apply: a change of an instance goes into the tab of its prefab, and is no override any
//! more once that is saved.

use super::*;
use rust_engine::engine::editor::instance_look::changes;
use rust_engine::engine::editor::instances::Target;
use rust_engine::engine::editor::prefab_apply::{ends, plan_apply, Applied};
use rust_engine::engine::scene::instance::Instance;
use std::collections::BTreeSet;
use uuid::Uuid;

/// It is in no file: a scene that was closed meanwhile has an override as any other.
pub(super) struct Waiting {
    scene: SceneId,
    /// That of the prefab.
    tab: SceneId,
    applied: Applied,
}

impl App {
    /// The path of the prefab that the instance `root` is of.
    fn prefab_of(&mut self, root: Uuid) -> Option<String> {
        let doc = self.document();
        let instance = doc.world.get::<&Instance>(doc.find(root)?).ok()?;
        Some(asset_source::clean(&instance.link.prefab))
    }

    /// Changes the prefab of the instance `root` in its own tab, which opens behind this one.
    pub(super) fn apply_to_prefab(&mut self, root: Uuid, targets: &[Target]) {
        self.interrupt_edit();
        let Some(prefab) = self.prefab_of(root) else {
            return;
        };
        let open = self.open_scene_on_file(&prefab);
        let Some(tab) = open.or_else(|| self.open_prefab_behind(&prefab)) else {
            return;
        };
        // Beside the scene in front, which is needed too.
        let tabs = &mut self.editor.scene.registry.dormant;
        let Some(place) = tabs.iter().position(|it| it.id == tab) else {
            return;
        };
        let mut parked = tabs.remove(place);
        let done = self.apply_in(&mut parked, root, targets);
        parked.dirty = parked.command_history.is_dirty();
        let is_saved = !parked.dirty;
        self.editor.scene.registry.dormant.insert(place, parked);

        let (applied, refused) = match done {
            Ok(done) => done,
            Err(error) => {
                let error = format!("Apply could not be done: {error}");
                self.editor.services.toasts.error(error.clone());
                self.editor.console.messages.push(LogMessage::error(error));
                (Vec::new(), Vec::new())
            }
        };
        self.tell_applied(&prefab, applied.len(), &refused);
        if applied.is_empty() && open.is_none() {
            // Nothing to see in it.
            self.close_scene(tab);
            return;
        }
        let scene = self.editor.scene.registry.active_id;
        let known = &mut self.editor.scene.applied;
        known.retain(|it| {
            let is_again = |new: &Applied| it.applied.is_same_place(new);
            it.scene != scene || !applied.iter().any(is_again)
        });
        if is_saved {
            // The file has them already. What was applied before still waits: a redo there can
            // bring it back.
            self.end_in(scene, &applied);
            return;
        }
        let new = applied.into_iter().map(|applied| Waiting {
            scene,
            tab,
            applied,
        });
        known.extend(new);
    }

    /// Saves the prefab that a change of the instance `root` waits for.
    pub(super) fn save_applied(&mut self, root: Uuid) {
        self.interrupt_edit();
        let front = self.editor.scene.registry.active_id;
        // Something else can wait for the prefab that it was of before.
        let tab = self
            .prefab_of(root)
            .and_then(|prefab| self.open_scene_on_file(&prefab));
        let Some(tab) = tab else {
            return;
        };
        self.switch_to_scene(tab);
        if self.editor.scene.registry.active_id != tab {
            // Else the scene would be written as a prefab.
            return;
        }
        let prefab = self.editor.scene.current_scene_relative.clone();
        if let Err(error) = self.write_active_prefab(&prefab) {
            self.report_save_failure(&prefab, &error.to_string());
        }
        self.switch_to_open_scene(front);
    }

    fn apply_in(
        &mut self,
        parked: &mut DormantScene,
        root: Uuid,
        targets: &[Target],
    ) -> Result<(Vec<Applied>, Vec<String>), String> {
        let (components, files) = {
            let scene = &self.editor.scene;
            (scene.components.clone(), scene.files.clone())
        };
        let (mut prefab, history, _) = parts_of(parked, &components, &files);
        let plan = plan_apply(&self.document(), root, targets, &prefab)?;
        if !plan.applied.is_empty() {
            history.execute(Box::new(plan.command), &mut prefab)?;
        }
        Ok((plan.applied, plan.refused))
    }

    fn tell_applied(&mut self, prefab: &str, count: usize, refused: &[String]) {
        let file = asset_source::file_name(prefab);
        let (toasts, console) = (
            &mut self.editor.services.toasts,
            &mut self.editor.console.messages,
        );
        if count > 0 {
            let text = format!("Applied {} to {file}", changes(count));
            console.push(LogMessage::info(text));
        }
        for why in refused {
            console.push(LogMessage::warning(format!("Not applied: {why}")));
        }
        match refused {
            [] => {}
            [why] => toasts.warning(format!("Not applied: {why}")),
            all => toasts.warning(format!(
                "{} were not applied to {file}. The Console says why.",
                changes(all.len())
            )),
        }
    }

    /// The prefab in `tab` is saved. What it and the instance both have is no override any
    /// more, and the rest waits no longer.
    pub(super) fn end_applied(&mut self, tab: SceneId) {
        let all = std::mem::take(&mut self.editor.scene.applied);
        let (ended, left): (Vec<_>, Vec<_>) = all.into_iter().partition(|it| it.tab == tab);
        self.editor.scene.applied = left;
        let scenes: BTreeSet<_> = ended.iter().map(|it| it.scene.0).collect();
        for scene in scenes.into_iter().map(SceneId) {
            let its = ended.iter().filter(|it| it.scene == scene);
            let its: Vec<_> = its.map(|it| it.applied.clone()).collect();
            self.end_in(scene, &its);
        }
    }

    fn end_in(&mut self, id: SceneId, applied: &[Applied]) {
        let (mut count, mut errors) = (0, Vec::new());
        let mut end = |doc: &mut SceneDocument, history: &mut CommandHistory| {
            for command in ends(doc, applied) {
                count += command.count();
                errors.extend(history.execute_keeping_redo(Box::new(command), doc).err());
            }
        };
        let mut name = self.editor.scene.current_scene_name.clone();
        if id == self.editor.scene.registry.active_id {
            let (mut doc, history, _) = self.document_parts();
            end(&mut doc, history);
        } else {
            let scene = &mut self.editor.scene;
            let mut parked = scene.registry.dormant.iter_mut();
            if let Some(parked) = parked.find(|it| it.id == id) {
                let (mut doc, history, _) = parts_of(parked, &scene.components, &scene.files);
                end(&mut doc, history);
                parked.dirty = parked.command_history.is_dirty();
                name.clone_from(&parked.display_name);
            }
        }
        let console = &mut self.editor.console.messages;
        for error in errors {
            let error = format!("An applied change stays an override: {error}");
            console.push(LogMessage::error(error));
        }
        // Else nobody knows why the scene is unsaved.
        let text = match count {
            0 => return,
            1 => "1 applied change is the prefab's now".to_string(),
            count => format!("{count} applied changes are the prefab's now"),
        };
        console.push(LogMessage::info(format!(
            "{name}: {text}. Save it to keep that."
        )));
    }

    /// A tab was closed. What was applied in it, or to it, is an override as any other.
    pub(super) fn forget_applied(&mut self, tab: SceneId) {
        let waiting = &mut self.editor.scene.applied;
        waiting.retain(|it| it.scene != tab && it.tab != tab);
    }

    /// What waits in the scene that is in front. An undo in the prefab can have taken it back.
    pub(super) fn waiting_in_front(&mut self) -> Vec<Applied> {
        let scene = &mut self.editor.scene;
        let front = scene.registry.active_id;
        let mut all = Vec::new();
        for parked in &mut scene.registry.dormant {
            let tab = parked.id;
            let its = scene.applied.iter();
            let its = its.filter(|it| it.scene == front && it.tab == tab);
            let its: Vec<_> = its.map(|it| &it.applied).collect();
            if its.is_empty() {
                continue;
            }
            let (prefab, ..) = parts_of(parked, &scene.components, &scene.files);
            all.extend(its.into_iter().filter(|it| it.is_in(&prefab)).cloned());
        }
        all
    }
}
