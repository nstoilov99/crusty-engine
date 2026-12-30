//! Apply: a change of an instance goes into the tab of its prefab, and is no override any
//! more once that is saved.

use super::*;
use rust_engine::engine::editor::give_back::{ends, give_back, Applied};
use rust_engine::engine::editor::instance_look::{changes, file_name};
use rust_engine::engine::editor::instances::Target;
use rust_engine::engine::scene::instance::Instance;
use uuid::Uuid;

/// It is in no file: a scene that was closed meanwhile has an override as any other.
pub(super) struct Waiting {
    scene: SceneId,
    /// That of the prefab.
    tab: SceneId,
    applied: Applied,
}

impl App {
    /// Changes the prefab of the instance `root` in its own tab, which opens behind this one.
    pub(super) fn apply_to_prefab(&mut self, root: Uuid, targets: &[Target]) {
        self.interrupt_edit();
        let doc = self.document();
        let prefab = doc.find(root).and_then(|entity| {
            let instance = doc.world.get::<&Instance>(entity).ok()?;
            Some(asset_source::clean(&instance.link.prefab))
        });
        let Some(prefab) = prefab else {
            return;
        };
        let tab = self.open_scene_on_file(&prefab);
        let Some(tab) = tab.or_else(|| self.open_prefab_behind(&prefab)) else {
            return;
        };
        // Beside the scene in front, which is needed too.
        let Some(mut parked) = self.editor.scene.registry.take_dormant(tab) else {
            return;
        };
        let done = self.apply_in(&mut parked, root, targets);
        parked.dirty = parked.command_history.is_dirty();
        let is_saved = !parked.dirty;
        self.editor.scene.registry.park(parked);

        let (applied, refused) = match done {
            Ok(done) => done,
            Err(error) => {
                let error = format!("Apply could not be done: {error}");
                self.editor.services.toasts.error(error.clone());
                self.editor.console.messages.push(LogMessage::error(error));
                return;
            }
        };
        let (count, scene) = (applied.len(), self.editor.scene.registry.active_id);
        for applied in applied {
            let known = &mut self.editor.scene.applied;
            known.retain(|it| it.scene != scene || !it.applied.is_same_place(&applied));
            known.push(Waiting {
                scene,
                tab,
                applied,
            });
        }
        self.tell_applied(&prefab, count, &refused);
        // It had them all.
        if is_saved {
            self.end_applied(tab);
        }
        self.show_applied();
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
        let plan = give_back(&self.document(), root, targets, &prefab)?;
        if !plan.applied.is_empty() {
            history.execute(Box::new(plan.command), &mut prefab)?;
        }
        Ok((plan.applied, plan.refused))
    }

    fn tell_applied(&mut self, prefab: &str, count: usize, refused: &[String]) {
        let file = file_name(prefab);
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
                "{} not applied to {file}, the Console says why",
                changes(all.len())
            )),
        }
    }

    /// The prefab in `tab` is saved. What it and the instance both have is no override any
    /// more, and the rest waits no longer.
    pub(super) fn end_applied(&mut self, tab: SceneId) {
        let all = std::mem::take(&mut self.editor.scene.applied);
        let (ended, left) = all.into_iter().partition(|it| it.tab == tab);
        self.editor.scene.applied = left;
        let mut ended: Vec<Waiting> = ended;
        while let Some(first) = ended.first() {
            let scene = first.scene;
            let (its, others) = ended.into_iter().partition(|it| it.scene == scene);
            ended = others;
            let its: Vec<Waiting> = its;
            self.end_in(scene, its.into_iter().map(|it| it.applied).collect());
        }
        self.show_applied();
    }

    fn end_in(&mut self, id: SceneId, applied: Vec<Applied>) {
        let mut errors = Vec::new();
        let mut end = |doc: &mut SceneDocument, history: &mut CommandHistory| {
            for command in ends(doc, &applied) {
                errors.extend(history.execute_beside(Box::new(command), doc).err());
            }
        };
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
            }
        }
        for error in errors {
            let error = format!("An applied change stays an override: {error}");
            self.editor.console.messages.push(LogMessage::error(error));
        }
    }

    /// A tab was closed. What was applied in it, or to it, is an override as any other.
    pub(super) fn forget_applied(&mut self, tab: SceneId) {
        let waiting = &mut self.editor.scene.applied;
        waiting.retain(|it| it.scene != tab && it.tab != tab);
        self.show_applied();
    }

    /// Tells the Inspector what waits in the scene that is in front.
    pub(super) fn show_applied(&mut self) {
        let scene = &mut self.editor.scene;
        let front = scene.registry.active_id;
        let mut shown = Vec::new();
        for parked in &mut scene.registry.dormant {
            let tab = parked.id;
            let waiting = scene.applied.iter();
            let its: Vec<_> = waiting
                .filter(|it| it.scene == front && it.tab == tab)
                .collect();
            if its.is_empty() {
                continue;
            }
            let (prefab, ..) = parts_of(parked, &scene.components, &scene.files);
            let is_in = its.into_iter().filter(|it| it.applied.is_in(&prefab));
            shown.extend(is_in.map(|it| it.applied.clone()));
        }
        scene.inspector_panel.applied = shown;
    }
}
