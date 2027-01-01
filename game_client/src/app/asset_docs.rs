//! The tabs of assets that need no other panel: what is open in them, their pictures, and what
//! a save or a changed file does to the rest of the editor.

use super::*;
use rust_engine::engine::assets::texture::Holds;
use rust_engine::engine::editor::asset_browser::{files_with_links, AssetUses};
use rust_engine::engine::editor::asset_docs::{
    asset_doc_panel, AssetDocCtx, AssetDocument, ClipPreview, MaterialDoc, MaterialPreviewRenderer,
    TextureDoc, TextureSlot,
};
use rust_engine::engine::editor::keymap::Keymap;
use rust_engine::engine::editor::mesh_editor::{MeshPreviewRenderer, MeshPreviewState};
use rust_engine::engine::gui::crusty::{Rect as CRect, TextureId, Ui as CUi};
use rust_engine::engine::rendering::frame_packet::FramePacket;
use rust_engine::engine::rendering::rendering_3d::{Material, MeshManager};
use rust_engine::engine::rendering::GpuContext;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::thread::JoinHandle;
use vulkano::image::view::ImageView;

/// What the render thread calls the picture of one of them, before the id of the tab.
pub(super) const PICTURE: &str = "asset_doc:";

/// The kind of a document and its path below the content folder.
pub(super) type DocKey = (AssetDocKind, String);

#[derive(Default)]
pub(super) struct AssetDocs {
    pub(super) open: BTreeMap<DocKey, AssetDocument>,
    /// The sound that the preview of the audio engine has.
    heard: Option<DocKey>,
    /// Why a tab has nothing to show, by its id.
    broken: HashMap<String, String>,
    pub(super) renderer: Option<MaterialPreviewRenderer>,
    /// The pictures in the registry of the main window, by the id of the tab.
    pictures: HashMap<String, CrustyMeshTexture>,
    /// Who has the asset of a tab in it.
    uses: HashMap<DocKey, Uses>,
    /// Looks for that in all files, for some tabs at once.
    search: Option<JoinHandle<Vec<(DocKey, Vec<String>)>>>,
}

struct Uses {
    /// As the last search found them. `None` before the first one.
    files: Option<Vec<String>>,
    /// They may be others by now. Nobody looks before the tab is drawn.
    is_old: bool,
    /// The next search is for this tab, too.
    is_wanted: bool,
    /// The last frame in which the tab was drawn.
    drawn: u64,
}

/// What a tab needs besides its document.
pub(super) struct AssetTab<'a> {
    pub tab: &'a str,
    pub key: DocKey,
    pub assets: &'a mut AssetBrowserPanel,
    pub inspector: &'a mut InspectorPanel,
    pub icons: &'a HashMap<String, TextureId>,
    pub focused: bool,
    /// Of a float window, which has a registry of its own and where the tab has the keys for
    /// undo. `None` in the main window.
    pub float: Option<(&'a HashMap<String, TextureId>, &'a Keymap)>,
}

fn tab_of((kind, path): &DocKey) -> String {
    dock_crusty::tab_id(&EditorTab::Asset(*kind, path.clone()))
}

impl AssetDocs {
    pub(super) fn ensure_renderer(
        &mut self,
        mesh_renderer: &MeshPreviewRenderer,
        gpu: &GpuContext,
    ) {
        if self.renderer.is_none() {
            let renderer = MaterialPreviewRenderer::new(
                mesh_renderer,
                gpu.queue.clone(),
                gpu.command_buffer_allocator.clone(),
                gpu.descriptor_set_allocator.clone(),
            );
            match renderer {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(why) => log::warn!("no material previews: {why}"),
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut CUi, rect: CRect, about: AssetTab) {
        let (kind, path) = &about.key;
        let Some(doc) = self.open.get_mut(&about.key) else {
            let why = self.broken.get(about.tab).map(String::as_str);
            return dock_crusty::missing_document_panel(ui, kind.name(), path, why);
        };
        let texture = match about.float {
            Some((pictures, _)) => pictures.get(about.tab).copied(),
            None => self.pictures.get(about.tab).and_then(|it| it.id),
        };
        let frame = ui.ctx().frame_index();
        let new = Uses {
            files: None,
            is_old: true,
            is_wanted: false,
            drawn: frame,
        };
        let uses = self.uses.entry(about.key.clone()).or_insert(new);
        // Meanwhile the user did something in another tab.
        uses.is_old |= frame.wrapping_sub(uses.drawn) > 1;
        uses.is_wanted |= std::mem::take(&mut uses.is_old);
        uses.drawn = frame;
        let ctx = AssetDocCtx {
            doc,
            texture,
            assets: about.assets,
            inspector: about.inspector,
            icons: about.icons,
            used_by: uses.files.as_deref(),
            focused: about.focused,
            keymap: about.float.map(|(_, keymap)| keymap),
        };
        asset_doc_panel(ui, rect, ctx);
    }

    /// Those with unsaved changes.
    pub(super) fn dirty(&self) -> impl Iterator<Item = (SecondaryWindowKind, String)> + '_ {
        let dirty = self.open.iter().filter(|(_, doc)| doc.is_dirty());
        dirty.map(|((kind, path), _)| (SecondaryWindowKind::Asset(*kind), path.clone()))
    }

    pub(super) fn close(&mut self, key: &DocKey) {
        self.open.remove(key);
        self.uses.remove(key);
    }

    pub(super) fn edit_state(&self, tab: &str) -> Option<palette::EditState> {
        let doc = self.open.iter().find(|(key, _)| tab_of(key) == tab)?.1;
        let (undo, redo) = doc.steps();
        let label = |verb: &str, what: &Option<String>| match what {
            Some(what) => format!("{verb} {what}"),
            None => verb.to_string(),
        };
        Some(palette::EditState {
            undo_label: label("Undo", &undo),
            can_undo: undo.is_some(),
            redo_label: label("Redo", &redo),
            can_redo: redo.is_some(),
            has_deletable: doc.can_delete(),
            ..Default::default()
        })
    }

    /// The picture of `tab`, once there is one, and whether it has content only in a frame
    /// that draws it.
    pub(super) fn picture(&self, tab: &str) -> Option<(Arc<ImageView>, bool)> {
        let doc = self.open.iter().find(|(key, _)| tab_of(key) == tab)?.1;
        match doc {
            AssetDocument::Material(doc) => {
                let (_, target) = doc.preview.as_ref()?;
                Some((target.texture.image_view(), true))
            }
            AssetDocument::Texture(doc) => Some((doc.uploaded.as_ref()?.1.clone(), false)),
            AssetDocument::Clip(doc) => {
                let target = doc.preview.gpu.as_ref()?;
                Some((target.texture.image_view(), true))
            }
            AssetDocument::Sound(_) => None,
        }
    }

    /// These files, by their `content_key`, are others now: clips, or models with characters.
    pub(super) fn clips_changed(&mut self, files: &BTreeSet<String>) {
        for doc in self.open.values_mut() {
            if let AssetDocument::Clip(doc) = doc {
                doc.files_changed(|path| files.contains(&asset_source::content_key(path)));
            }
        }
    }

    pub(super) fn picture_has_id(&mut self, name: &str, id: TextureId) {
        let tab = name.strip_prefix(PICTURE);
        if let Some(picture) = tab.and_then(|tab| self.pictures.get_mut(tab)) {
            picture.id = Some(id);
        }
    }

    /// Tells the render thread which pictures are new, are others now, or are gone. `previews`
    /// are drawn in this frame.
    pub(super) fn register(
        &mut self,
        packet: &mut FramePacket,
        previews: &[(String, PreviewPass)],
    ) {
        let open: Vec<String> = self.open.keys().map(tab_of).collect();
        self.pictures.retain(|tab, picture| {
            let stays = open.contains(tab);
            if let Some(id) = picture.id.filter(|_| !stays) {
                packet.crusty_native_removals.push(id);
            }
            stays
        });
        for tab in open {
            let Some((view, is_drawn)) = self.picture(&tab) else {
                continue;
            };
            if is_drawn && !previews.iter().any(|(of, _)| *of == tab) {
                continue;
            }
            let Some(known) = self.pictures.get_mut(&tab) else {
                let name = format!("{PICTURE}{tab}");
                packet
                    .crusty_native_registrations
                    .push((name, view.clone()));
                let picture = CrustyMeshTexture { id: None, view };
                self.pictures.insert(tab, picture);
                continue;
            };
            if let Some(id) = known.id.filter(|_| !Arc::ptr_eq(&known.view, &view)) {
                packet.crusty_native_updates.push((id, view.clone()));
                known.view = view;
            }
        }
    }
}

impl App {
    /// Loads the asset for a tab that is there already.
    pub(super) fn hydrate_asset(&mut self, key: &DocKey) -> Result<(), String> {
        let docs = &mut self.editor.scene.asset_docs;
        let tab = tab_of(key);
        match AssetDocument::open(key.0, AssetFiles::game(), &key.1) {
            Ok(doc) => {
                docs.broken.remove(&tab);
                docs.open.insert(key.clone(), doc);
                Ok(())
            }
            Err(why) => {
                docs.broken.insert(tab, why.clone());
                Err(why)
            }
        }
    }

    /// Opens the viewer of an asset, or goes to its tab.
    pub(super) fn open_asset_document(&mut self, kind: AssetDocKind, path: String) {
        let key = (kind, path);
        let tab = tab_of(&key);
        self.hydration_failed.remove(&tab);
        if !self.editor.scene.asset_docs.open.contains_key(&key) {
            if let Err(why) = self.hydrate_asset(&key) {
                self.cannot_open(&key.1, &why);
                return;
            }
        }
        self.show_tab(EditorTab::Asset(key.0, key.1));
    }

    /// Whoever double-clicked looks at the asset browser, not at the console.
    pub(super) fn cannot_open(&mut self, path: &str, why: &str) {
        let text = format!("Cannot open {path}: {why}");
        self.editor.services.toasts.error(text.clone());
        self.editor.console.messages.push(LogMessage::error(text));
    }

    /// Opens a copy of work that was not saved.
    pub(super) fn restore_asset(
        &mut self,
        kind: AssetDocKind,
        path: String,
        text: &str,
    ) -> Result<(), String> {
        let doc = AssetDocument::restore(kind, AssetFiles::game(), &path, text)?;
        let docs = &mut self.editor.scene.asset_docs;
        docs.open.insert((kind, path.clone()), doc);
        self.show_tab(EditorTab::Asset(kind, path));
        Ok(())
    }

    /// Finds who has the assets of the tabs in it that want to know. The files are read beside
    /// the editor: a project has many. A headless run waits for it, so that it is the same
    /// every time.
    pub(super) fn look_for_uses(&mut self) {
        if self.editor.scene.asset_docs.search.is_none() {
            self.start_search();
        }
        let is_headless = self.core.output.is_headless();
        let docs = &mut self.editor.scene.asset_docs;
        let is_done = |search: &mut JoinHandle<_>| is_headless || search.is_finished();
        let Some(search) = docs.search.take_if(is_done) else {
            return;
        };
        for (key, files) in search.join().unwrap_or_default() {
            if let Some(uses) = docs.uses.get_mut(&key) {
                uses.files = Some(files);
            }
        }
    }

    fn start_search(&mut self) {
        let uses = self.editor.scene.asset_docs.uses.iter_mut();
        let wanted =
            uses.filter_map(|(key, uses)| std::mem::take(&mut uses.is_wanted).then(|| key.clone()));
        let wanted: Vec<DocKey> = wanted.collect();
        if wanted.is_empty() {
            return;
        }
        let found = wanted.into_iter().map(|key| {
            let open = self.open_uses_of(&key.1);
            (key, open)
        });
        let mut found: Vec<(DocKey, AssetUses)> = found.collect();
        let scene = &self.editor.scene;
        let all = files_with_links(&scene.asset_browser.registry);
        let files = scene.files.clone();
        let search = std::thread::spawn(move || {
            let assets = found.iter_mut().map(|(key, uses)| (&*key.1, uses));
            AssetUses::saved_of_all(assets, &files, &all);
            let found = found.into_iter().map(|(key, uses)| (key, uses.files()));
            found.collect()
        });
        self.editor.scene.asset_docs.search = Some(search);
    }

    pub(super) fn active_asset_document(&mut self) -> Option<&mut AssetDocument> {
        let tab = self.edit_target_document()?;
        let mut open = self.editor.scene.asset_docs.open.iter_mut();
        open.find(|(key, _)| tab_of(key) == tab).map(|(_, doc)| doc)
    }

    pub(super) fn save_asset_document(&mut self, key: &DocKey) -> Result<(), String> {
        let Some(doc) = self.editor.scene.asset_docs.open.get_mut(key) else {
            return Ok(());
        };
        // The file can be newer, or have comments that a save would drop.
        if !doc.is_dirty() {
            return Ok(());
        }
        doc.save()?;
        if let AssetDocument::Clip(doc) = doc {
            // Characters that run take the markers in their next frame.
            for clip in doc.assets() {
                self.content_changed(&clip);
            }
            return Ok(());
        }
        // The scene shows it from the next frame on, whether somebody watches the files or not.
        self.core.materials.file_changed(&key.1);
        let browser = &mut self.editor.scene.asset_browser;
        if let Some(asset) = browser.registry.get_by_path(std::path::Path::new(&key.1)) {
            browser.thumbnails.renew(asset);
        }
        self.asset_files_changed(&key.1);
        Ok(())
    }

    /// The file at `path` is another one now.
    pub(super) fn asset_files_changed(&mut self, path: &str) {
        let changed = asset_source::content_key(path);
        let is_it = |path: &str| asset_source::content_key(path) == changed;
        let messages = &mut self.editor.console.messages;
        for uses in self.editor.scene.asset_docs.uses.values_mut() {
            uses.is_old = true;
        }
        for ((_, path), doc) in &mut self.editor.scene.asset_docs.open {
            let doc = match doc {
                AssetDocument::Material(doc) => doc,
                AssetDocument::Texture(doc) => {
                    if is_it(path) {
                        doc.file_changed();
                    }
                    continue;
                }
                AssetDocument::Sound(doc) => {
                    if is_it(path) {
                        doc.file_changed();
                    }
                    continue;
                }
                // `clips_changed` tells it, once a model is imported again.
                AssetDocument::Clip(_) => continue,
            };
            let knew = doc.changed_on_disk;
            doc.files_changed(is_it);
            doc.textures.retain(|_, (path, _)| !is_it(path));
            if doc.changed_on_disk && !knew {
                messages.push(LogMessage::warning(format!(
                    "{path} changed on disk; keeping your unsaved changes"
                )));
            }
        }
    }

    /// Does what the tabs of sounds want, and tells them what is heard now.
    pub(super) fn play_sounds(&mut self) {
        let docs = &mut self.editor.scene.asset_docs;
        let mut engine = self.core.game_world.resource_mut::<AudioEngine>();
        for (key, doc) in &mut docs.open {
            let AssetDocument::Sound(doc) = doc else {
                continue;
            };
            let is_heard = docs.heard.as_ref() == Some(key);
            if doc.play_with(engine.as_deref_mut(), is_heard) {
                docs.heard = Some(key.clone());
            } else if is_heard {
                docs.heard = None;
            }
        }
        // Its tab was closed.
        if docs
            .heard
            .as_ref()
            .is_some_and(|key| !docs.open.contains_key(key))
        {
            docs.heard = None;
            if let Some(engine) = engine {
                engine.stop_preview();
            }
        }
    }

    /// The pictures of the tabs that were drawn in the last frame, by the ids of the tabs.
    pub fn build_asset_previews(&mut self) -> Vec<(String, PreviewPass)> {
        let gpu = self.core.renderer.gpu.clone();
        let docs = &mut self.editor.scene.asset_docs;
        for doc in docs.open.values_mut() {
            if let AssetDocument::Texture(doc) = doc {
                upload_picture(doc, &gpu);
            }
        }
        let mesh_renderer = self.editor.mesh_preview_renderer.as_ref();
        let Some(mesh_renderer) = mesh_renderer.filter(|_| !docs.open.is_empty()) else {
            return Vec::new();
        };
        docs.ensure_renderer(mesh_renderer, &gpu);
        let Some(renderer) = &docs.renderer else {
            return Vec::new();
        };
        let mut wanted = Vec::new();
        for doc in docs.open.values() {
            if let AssetDocument::Clip(doc) = doc {
                wanted.extend(doc.preview.mesh.clone());
            }
        }
        Self::load_preview_meshes(&self.core.asset_manager, &wanted, "Clip preview");
        let meshes = self.core.asset_manager.meshes.read();
        let mut result = Vec::new();
        for (key, doc) in &mut docs.open {
            let doc = match doc {
                AssetDocument::Material(doc) => doc,
                AssetDocument::Clip(doc) => {
                    if std::mem::take(&mut doc.is_drawn) {
                        let pass = pass_of_clip(&mut doc.preview, mesh_renderer, &meshes, &gpu);
                        result.extend(pass.map(|pass| (tab_of(key), pass)));
                    }
                    continue;
                }
                AssetDocument::Texture(_) | AssetDocument::Sound(_) => continue,
            };
            if !std::mem::take(&mut doc.is_drawn) {
                continue;
            }
            let material = material_of(
                doc,
                &self.core.asset_manager,
                self.core.materials.fallback(),
            );
            // Before anything samples them.
            if let Err(why) = gpu.upload() {
                log::warn!("material preview: {why}");
                continue;
            }
            let pass = target_of(doc, mesh_renderer, &meshes, &gpu)
                .and_then(|target| renderer.render(target, &meshes, &material));
            match pass {
                Ok(pass) => result.extend(pass.map(|pass| (tab_of(key), pass))),
                Err(why) => log::warn!("material preview: {why}"),
            }
        }
        result
    }
}

fn pass_of_clip(
    preview: &mut ClipPreview,
    renderer: &MeshPreviewRenderer,
    meshes: &MeshManager,
    gpu: &GpuContext,
) -> Option<PreviewPass> {
    let target = SkinnedPreviewTarget {
        mesh: &preview.mesh,
        gpu: &mut preview.gpu,
        gpu_mesh: &mut preview.gpu_mesh,
        skeleton: preview.skeleton.as_ref(),
        what: "Clip preview",
    };
    let commands = &gpu.command_buffer_allocator;
    record_skinned_preview(renderer, meshes, &gpu.queue, commands, target)
}

/// Gives the GPU what the tab shows of the picture, if it has something else.
fn upload_picture(doc: &mut TextureDoc, gpu: &GpuContext) {
    let known = doc.uploaded.as_ref().map(|(shown, _)| *shown);
    let Some(wanted) = doc.wanted.filter(|wanted| known != Some(*wanted)) else {
        return;
    };
    let picture = doc.make(wanted);
    let view = gpu.textures.add_picture(&picture, Holds::Color);
    match view.and_then(|view| gpu.upload().map(|()| view)) {
        Ok(view) => doc.uploaded = Some((wanted, view)),
        Err(why) => doc.problem = Some(why.to_string()),
    }
    // One that failed is not tried in every frame.
    doc.wanted = None;
}

/// The material as it is in the tab, with the textures that can be read.
fn material_of(doc: &mut MaterialDoc, assets: &AssetManager, fallback: &Material) -> Material {
    doc.problems.clear();
    for slot in TextureSlot::ALL {
        let path = doc.texture(slot);
        if path.is_empty() {
            doc.textures.remove(&slot);
            continue;
        }
        let known = doc.textures.get(&slot);
        if known.is_none_or(|(of, _)| *of != path) {
            let view = assets.textures.load(&path, slot.holds());
            let view = view.map_err(|why| format!("Cannot show {path}: {why}"));
            doc.textures.insert(slot, (path, view));
        }
        if let Some((_, Err(why))) = doc.textures.get(&slot) {
            doc.problems.push((slot, why.clone()));
        }
    }
    let view = |slot, instead: &Arc<ImageView>| match doc.textures.get(&slot) {
        Some((_, Ok(view))) => view.clone(),
        _ => instead.clone(),
    };
    let factors = doc.factors();
    Material {
        albedo: view(TextureSlot::BaseColor, &fallback.albedo),
        normal: view(TextureSlot::Normal, &fallback.normal),
        metallic_roughness: view(TextureSlot::MetalRough, &fallback.metallic_roughness),
        ao: view(TextureSlot::Occlusion, &fallback.ao),
        base_color_factor: factors.base_color,
        metallic_factor: factors.metallic,
        roughness_factor: factors.roughness,
        emissive_factor: factors.emissive,
    }
}

/// The render target of a material, for the shape and the size that its tab wants.
fn target_of<'a>(
    doc: &'a mut MaterialDoc,
    renderer: &MeshPreviewRenderer,
    meshes: &MeshManager,
    gpu: &GpuContext,
) -> Result<&'a MeshPreviewState, Box<dyn std::error::Error>> {
    let clear = |target: &MeshPreviewState| {
        let commands = gpu.command_buffer_allocator.clone();
        target.texture.clear(gpu.queue.clone(), commands)
    };
    let mut before = doc.preview.take();
    if before.as_ref().is_none_or(|(of, _)| *of != doc.shape) {
        let mut target = MeshPreviewState::new(renderer, meshes, doc.shape.mesh())?;
        clear(&target)?;
        // Seen from the same side.
        if let Some((_, before)) = &before {
            target.size = before.size;
            (target.orbit_yaw, target.orbit_pitch) = (before.orbit_yaw, before.orbit_pitch);
            target.light = before.light;
        }
        before = Some((doc.shape, target));
    }
    let (_, target) = doc.preview.insert(before.ok_or("no shape")?);
    let (width, height) = target.size;
    if target.resize(renderer, width, height)? {
        clear(target)?;
    }
    Ok(target)
}
