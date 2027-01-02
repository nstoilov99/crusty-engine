//! Prefabs that are made in the editor, and who uses one that goes.

use super::*;
use rust_engine::engine::editor::asset_browser::{who_uses, AssetUses};
use rust_engine::engine::editor::autosave::CopyOf;
use rust_engine::engine::editor::make_prefab::{free_variant_path, make_prefab, variant_of};
use rust_engine::engine::scene::instance::Instance;
use rust_engine::engine::scene::prefab::{is_at, users_of};
use std::path::Path;

impl App {
    /// Why no new prefab can be written to `path`.
    fn why_taken(&self, path: &str) -> Option<&'static str> {
        if self.editor.scene.files.exists(path) {
            return Some("already exists. Choose another name");
        }
        // Its next save would write over the new one.
        let open = self.open_scene_on_file(path);
        open.map(|_| "is still open in a tab. Close that, or choose another name")
    }

    /// Asks for the name of a prefab that is made of `entity`.
    pub(super) fn ask_for_prefab(&mut self, entity: hecs::Entity) {
        match NewPrefab::new(&self.document(), entity) {
            Ok(dialog) => {
                let dialog = dialog.with_free_name(|path| self.why_taken(path).is_some());
                self.editor.scene.new_prefab = Some(dialog);
            }
            Err(why) => self.after_edit("Create Prefab", Err(why)),
        }
    }

    /// What the dialogs in front have to know of the files and of the open scenes.
    pub(super) fn look_for_prefabs(&mut self) {
        let path = self.editor.scene.new_prefab.as_ref();
        let taken = path
            .and_then(NewPrefab::path)
            .and_then(|path| self.why_taken(&path));
        if let Some(dialog) = &mut self.editor.scene.new_prefab {
            dialog.taken = taken;
        }
        fn replacement(
            scene: &mut SceneEditorState,
        ) -> Option<(
            String,
            &mut rust_engine::engine::editor::dialogs_crusty::ReplacementUsers,
        )> {
            rust_engine::engine::editor::dialogs_crusty::replacement_to_check(
                scene.save_as_dialog.as_mut(),
                scene.import_dialog.as_mut(),
                &mut scene.asset_browser,
            )
        }
        if let Some((path, _)) = replacement(&mut self.editor.scene) {
            let users = self.uses_of(&path);
            if let Some((_, review)) = replacement(&mut self.editor.scene) {
                review.set(users);
            }
        }
        let question = self.editor.scene.asset_browser.delete_confirmation.as_ref();
        let asked = question.filter(|it| it.users.is_none());
        if let Some(path) = asked.map(|it| it.path()) {
            let users = self.uses_of(&path);
            if let Some(question) = &mut self.editor.scene.asset_browser.delete_confirmation {
                question.users = Some(users);
            }
        }
    }

    /// What has the asset or the folder at `path` in it: what is open, as it is now, and what
    /// is saved.
    pub(super) fn uses_of(&self, path: &str) -> AssetUses {
        let scene = &self.editor.scene;
        let mut users = self.open_uses_of(&[path]).remove(0);
        users.saved(path, &scene.files, &scene.asset_browser.registry);
        users
    }

    /// Of that what is open, for each of the `paths`. It reads no file, and it goes through
    /// the scenes and writes the documents down once for all.
    pub(super) fn open_uses_of(&self, paths: &[&str]) -> Vec<AssetUses> {
        let scene = &self.editor.scene;
        let users = paths.iter().map(|path| (*path, AssetUses::default()));
        let mut users: Vec<_> = users.collect();
        AssetUses::scene(
            &mut users,
            &scene.components,
            self.core.game_world.hecs(),
            &scene.current_scene_relative,
            true,
        );
        for other in &scene.registry.dormant {
            AssetUses::scene(
                &mut users,
                &scene.components,
                other.world.hecs(),
                &other.relative_path,
                false,
            );
        }
        // Include edits that have not reached disk yet, even a table cell
        // that still has the keyboard. Use the same snapshot as autosave.
        for (kind, key) in self.documents_to_save(true) {
            let of = CopyOf::Document(kind, key.clone());
            let text = self.text_to_copy(&of);
            for (path, users) in &mut users {
                match &text {
                    Ok(text) => users.document(path, &key, text),
                    Err(_) => users.unreadable += 1,
                }
            }
        }
        users.into_iter().map(|(_, users)| users).collect()
    }

    /// The scenes and prefabs that have the prefab at `path` in them, or one that is in the
    /// folder `path`: those that are saved, and those that are open.
    fn users_of(&self, path: &str) -> Vec<String> {
        let scene = &self.editor.scene;
        let registry = &scene.asset_browser.registry;
        let prefabs = registry.paths(AssetType::Prefab);
        // Of anything else there are none, and all scenes are many files.
        if !is_prefab(path) && !prefabs.iter().any(|it| is_at(it, path)) {
            return Vec::new();
        }
        let mut all = registry.paths(AssetType::Scene);
        all.extend(prefabs);
        let mut users = users_of(&scene.files, all, path);
        let front = (
            &scene.current_scene_relative,
            &scene.current_scene_name,
            &self.core.game_world,
        );
        let parked = scene.registry.dormant.iter();
        let parked = parked.map(|it| (&it.relative_path, &it.display_name, &it.world));
        for (file, name, world) in std::iter::once(front).chain(parked) {
            let mut links = world.hecs().query::<&Instance>();
            let mut links = links.iter();
            let name = if file.is_empty() { name } else { file };
            let is_user = !is_at(file, path) && links.any(|(_, it)| is_at(&it.link.prefab, path));
            if is_user && !users.contains(name) {
                users.push(name.clone());
            }
        }
        users
    }

    /// Writes the prefab that the dialog has the name of, and puts an instance of it where
    /// the object was.
    pub(super) fn poll_new_prefab(&mut self) {
        // What the game made of the scene is nothing to keep.
        if self.play_mode() != PlayMode::Edit {
            self.editor.scene.new_prefab = None;
        }
        let Some(dialog) = self.editor.scene.new_prefab.as_mut() else {
            return;
        };
        if !std::mem::take(&mut dialog.commit) {
            return;
        }
        let (root, path) = (dialog.root, dialog.path());
        // It may be there since the dialog looked.
        let Some(path) = path.filter(|path| self.why_taken(path).is_none()) else {
            return;
        };
        self.interrupt_edit();
        let (mut doc, history, _) = self.document_parts();
        let made = doc.find(root).ok_or("it is not there any more".to_string());
        let made = made.and_then(|root| make_prefab(&doc, root, &path));
        let done = made.and_then(|(prefab, command)| {
            prefab.save(doc.registry, doc.files, &path)?;
            history.execute(Box::new(command), &mut doc).map_err(|why| {
                match delete_asset(doc.files, &path) {
                    Ok(()) => why,
                    Err(error) => format!("{why}, and {path} was left behind: {error}"),
                }
            })
        });
        if done.is_ok() {
            self.editor.scene.new_prefab = None;
            self.crusty_gui.context_mut().clear_focus();
        }
        self.tell_edits();
        let done = done.map(|done| (format!("{} in {path}", done.description), done.new));
        self.after_edit("Create Prefab", done);
        self.editor.scene.asset_browser.request_rescan();
    }

    /// Writes a variant of the prefab at `base` beside it, whose name the user can type then.
    pub(super) fn create_variant(&mut self, base: &Path) {
        let base = asset_source::with_slashes(base);
        let path = free_variant_path(&base, |path| self.why_taken(path).is_some());
        let scene = &mut self.editor.scene;
        let mut messages = Vec::new();
        let made = variant_of(&scene.components, &scene.files, &base, &mut messages)
            .and_then(|variant| variant.save(&scene.components, &scene.files, &path));
        let console = &mut self.editor.console.messages;
        console.extend(scene_messages(&path, messages));
        match made {
            Ok(()) => {
                let text = format!("Created {path}, a variant of {base}");
                console.push(LogMessage::info(text));
                let browser = &mut scene.asset_browser;
                browser.select_and_rename_after_rescan(path.into());
            }
            Err(error) => self.after_edit("Create Prefab Variant", Err(error)),
        }
    }

    /// A prefab, or a folder with some in it, is at `new` now. Those that have it keep the old
    /// path.
    pub(super) fn tell_users_of(&mut self, old: &Path, new: &Path) {
        let [old, new] = [old, new].map(asset_source::with_slashes);
        let users = self.users_of(&old);
        if users.is_empty() {
            return;
        }
        let text = format!("{old} is {new} now. {}", who_uses(&users, &old));
        let console = &mut self.editor.console.messages;
        console.push(LogMessage::warning(text.replace('\n', " ")));
        let way_out = "Give it its old name again, or choose the new one under Prefab in the \
                       Inspector.";
        let dialogs = &mut self.editor.services.dialogs;
        dialogs.info("Prefab in Use", format!("{text}\n\n{way_out}"));
        self.show_main_window();
    }
}
