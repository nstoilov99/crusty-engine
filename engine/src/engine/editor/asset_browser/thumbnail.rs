//! Thumbnail cache for asset browser
//!
//! Provides async thumbnail generation with memory and disk caching.
//! Model thumbnails are rendered as 3D previews on a background thread
//! using an offscreen GPU render pass.

use crate::engine::assets::{AssetId, AssetMetadata, AssetType};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::SystemTime;

use super::super::scene_pictures;
use super::thumbnail_renderer::GpuThumbnailContext;
use crate::engine::rendering::frame_packet::{CapturedFrame, ViewportPicture};

/// Size of generated thumbnails (square)
pub const THUMBNAIL_SIZE: u32 = 128;

/// Raw RGBA8 thumbnail image produced by the worker thread and consumed by
/// the crusty upload path.
#[derive(Debug, Clone)]
pub struct RgbaImage {
    /// `[width, height]` in pixels.
    pub size: [usize; 2],
    /// Row-major RGBA8, `size[0] * size[1] * 4` bytes long.
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    /// Wrap a raw RGBA8 pixel buffer. Copies the input.
    pub fn from_rgba_unmultiplied(size: [usize; 2], rgba: &[u8]) -> Self {
        debug_assert_eq!(rgba.len(), size[0] * size[1] * 4);
        Self {
            size,
            rgba: rgba.to_vec(),
        }
    }
}

/// Request to generate a thumbnail
struct ThumbnailRequest {
    id: AssetId,
    path: PathBuf,
    asset_type: AssetType,
    /// To keep as the scene's picture first.
    new_picture: Option<(SystemTime, CapturedFrame)>,
}

/// Result of thumbnail generation
struct ThumbnailResult {
    id: AssetId,
    image_data: Option<RgbaImage>,
}

/// Cache for asset thumbnails.
///
/// Manages generation of thumbnails on a worker thread and hands finished
/// pixels to the render thread for GPU upload. The crusty texture id is
/// returned via [`crusty_texture_id`](Self::crusty_texture_id).
pub struct ThumbnailCache {
    /// Headless: [`Self::poll_crusty`] waits for every thumbnail asked for
    /// this frame, so a thumbnail appears on the same frame in every run.
    pub synchronous: bool,
    /// Assets currently being generated
    pending: std::collections::HashSet<AssetId>,
    /// Assets that turned out to have no picture: not asked for again until
    /// the assets are scanned.
    missing: std::collections::HashSet<AssetId>,
    /// Channel to send requests to worker thread
    request_tx: Option<mpsc::Sender<ThumbnailRequest>>,
    /// Channel to receive results from worker thread; `None` once dropped,
    /// which is what stops the worker (see `Drop`).
    result_rx: Option<mpsc::Receiver<ThumbnailResult>>,
    /// The worker owns clones of the device and allocators; joined on drop
    /// so they are released before the cache's owner finishes dropping.
    worker: Option<thread::JoinHandle<()>>,
    _assets_root: PathBuf,
    /// Registered crusty texture ids.
    #[cfg(feature = "editor")]
    crusty_ids: HashMap<AssetId, crusty_gui::paint::TextureId>,
    /// Generated thumbnails sent to the render thread for upload, whose
    /// texture ids haven't come back yet.
    #[cfg(feature = "editor")]
    crusty_uploading: std::collections::HashSet<AssetId>,
    #[cfg(feature = "editor")]
    replaced: Vec<crusty_gui::paint::TextureId>,
    /// Retained pixel data for material thumbnails, so secondary OS windows
    /// (each with its own texture registry) can upload their own copies.
    #[cfg(feature = "editor")]
    crusty_rgba: HashMap<AssetId, (Vec<u8>, u32, u32)>,
    /// Assets known to be materials (set on request) — controls rgba retention.
    #[cfg(feature = "editor")]
    material_ids: std::collections::HashSet<AssetId>,
}

impl ThumbnailCache {
    /// Create a new thumbnail cache with GPU context for 3D model rendering.
    pub fn new(assets_root: PathBuf, gpu_ctx: Option<GpuThumbnailContext>) -> Self {
        let (request_tx, request_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();

        // Spawn worker thread
        let root = assets_root.clone();
        let worker = thread::spawn(move || {
            thumbnail_worker(request_rx, result_tx, root, gpu_ctx);
        });

        Self {
            synchronous: false,
            pending: std::collections::HashSet::new(),
            missing: std::collections::HashSet::new(),
            request_tx: Some(request_tx),
            result_rx: Some(result_rx),
            worker: Some(worker),
            _assets_root: assets_root,
            #[cfg(feature = "editor")]
            crusty_ids: HashMap::new(),
            #[cfg(feature = "editor")]
            crusty_uploading: std::collections::HashSet::new(),
            #[cfg(feature = "editor")]
            replaced: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_rgba: HashMap::new(),
            #[cfg(feature = "editor")]
            material_ids: std::collections::HashSet::new(),
        }
    }

    /// Request thumbnail generation
    fn request_thumbnail(&mut self, asset: &AssetMetadata) {
        if !asset.asset_type.has_thumbnail() {
            return;
        }

        #[cfg(feature = "editor")]
        if asset.asset_type == AssetType::Material {
            self.material_ids.insert(asset.id);
        }

        self.request(ThumbnailRequest {
            id: asset.id,
            path: asset.path.clone(),
            asset_type: asset.asset_type,
            new_picture: None,
        });
    }

    fn request(&mut self, request: ThumbnailRequest) {
        let id = request.id;
        if let Some(tx) = &self.request_tx {
            if tx.send(request).is_ok() {
                self.pending.insert(id);
            }
        }
    }

    /// Crusty texture id for an asset's thumbnail, requesting generation on
    /// first sight. `None` while generating/uploading — the panel draws its
    /// own placeholder. Poll [`Self::poll_crusty`] each frame to drive it.
    #[cfg(feature = "editor")]
    pub fn crusty_texture_id(
        &mut self,
        asset: &AssetMetadata,
    ) -> Option<crusty_gui::paint::TextureId> {
        if asset.asset_type == AssetType::Scene {
            return self.scene_picture(&asset.path.to_string_lossy());
        }
        if let Some(id) = self.crusty_ids.get(&asset.id) {
            return Some(*id);
        }
        if self.is_unknown(asset.id) {
            self.request_thumbnail(asset);
        }
        None
    }

    /// The picture of a scene, a scene template or a sample, from
    /// [`scene_pictures`]. `None` when it has none, or not yet.
    #[cfg(feature = "editor")]
    pub fn scene_picture(&mut self, scene: &str) -> Option<crusty_gui::paint::TextureId> {
        let scene = &scene_pictures::key(scene);
        let id = scene_picture_id(scene);
        if let Some(texture) = self.crusty_ids.get(&id) {
            return Some(*texture);
        }
        if self.is_unknown(id) {
            self.request_scene_picture(scene, None);
        }
        None
    }

    /// Keep `pixels` as the picture of its scene. The old one shows until the
    /// new one is there: the worker answers in order.
    #[cfg(feature = "editor")]
    pub fn save_scene_picture(&mut self, picture: ViewportPicture, pixels: CapturedFrame) {
        self.request_scene_picture(&picture.scene, Some((picture.at, pixels)));
    }

    #[cfg(feature = "editor")]
    fn request_scene_picture(
        &mut self,
        scene: &str,
        new_picture: Option<(SystemTime, CapturedFrame)>,
    ) {
        self.request(ThumbnailRequest {
            id: scene_picture_id(scene),
            path: PathBuf::from(scene),
            asset_type: AssetType::Scene,
            new_picture,
        });
    }

    /// Textures that a newer one took the place of, to remove.
    #[cfg(feature = "editor")]
    pub fn take_replaced(&mut self) -> Vec<crusty_gui::paint::TextureId> {
        std::mem::take(&mut self.replaced)
    }

    /// Ask again for what had no picture: its file may be another one now.
    pub fn retry_missing(&mut self) {
        self.missing.clear();
    }

    #[cfg(feature = "editor")]
    fn is_unknown(&self, id: AssetId) -> bool {
        let sets = [&self.pending, &self.crusty_uploading, &self.missing];
        !sets.iter().any(|set| set.contains(&id))
    }

    /// Drain finished worker results into upload commands for the frame
    /// packet. The render thread uploads + registers them and answers with
    /// `RenderEvent::CrustyTexturesRegistered`, which feeds
    /// [`Self::apply_crusty_registered`].
    #[cfg(feature = "editor")]
    pub fn poll_crusty(
        &mut self,
    ) -> Vec<crate::engine::rendering::frame_packet::CrustyTextureUpload> {
        let mut out = Vec::new();
        // The worker answers every request, in request order.
        let next = |cache: &Self| {
            let rx = cache.result_rx.as_ref()?;
            match cache.synchronous && !cache.pending.is_empty() {
                true => rx.recv().ok(),
                false => rx.try_recv().ok(),
            }
        };
        while let Some(result) = next(self) {
            self.pending.remove(&result.id);
            if result.image_data.is_none() {
                self.missing.insert(result.id);
            }
            if let Some(img) = result.image_data {
                self.missing.remove(&result.id);
                let (w, h) = (img.size[0] as u32, img.size[1] as u32);
                let rgba = img.rgba;
                if self.material_ids.contains(&result.id) {
                    self.crusty_rgba.insert(result.id, (rgba.clone(), w, h));
                }
                self.crusty_uploading.insert(result.id);
                out.push(
                    crate::engine::rendering::frame_packet::CrustyTextureUpload {
                        id: result.id,
                        rgba,
                        width: w,
                        height: h,
                    },
                );
            }
        }
        out
    }

    /// Retained pixel data for a material thumbnail (for secondary windows).
    #[cfg(feature = "editor")]
    pub fn crusty_rgba(&self, id: AssetId) -> Option<&(Vec<u8>, u32, u32)> {
        self.crusty_rgba.get(&id)
    }

    /// All retained material thumbnails (for secondary-window registration).
    #[cfg(feature = "editor")]
    pub fn crusty_rgba_iter(&self) -> impl Iterator<Item = (AssetId, &(Vec<u8>, u32, u32))> {
        self.crusty_rgba.iter().map(|(k, v)| (*k, v))
    }

    /// Record texture ids the render thread registered for earlier uploads.
    #[cfg(feature = "editor")]
    pub fn apply_crusty_registered(
        &mut self,
        registered: Vec<(AssetId, crusty_gui::paint::TextureId)>,
    ) {
        for (id, tex) in registered {
            self.crusty_uploading.remove(&id);
            self.replaced.extend(self.crusty_ids.insert(id, tex));
        }
    }

    /// Invalidate a thumbnail (e.g., after file modification)
    pub fn invalidate(&mut self, id: AssetId) {
        self.pending.remove(&id);
        self.missing.remove(&id);
        #[cfg(feature = "editor")]
        {
            // The old GPU texture stays registered (no cross-thread remove
            // path yet) — a stale id is dropped, not reused.
            self.crusty_ids.remove(&id);
            self.crusty_uploading.remove(&id);
            self.crusty_rgba.remove(&id);
        }
    }

    /// Clear all cached thumbnails
    pub fn clear(&mut self) {
        self.pending.clear();
        self.missing.clear();
        #[cfg(feature = "editor")]
        {
            self.crusty_ids.clear();
            self.crusty_uploading.clear();
            self.crusty_rgba.clear();
        }
    }

    /// Get cache statistics
    pub fn stats(&self) -> ThumbnailCacheStats {
        ThumbnailCacheStats {
            cached: 0,
            pending: self.pending.len(),
        }
    }
}

impl Drop for ThumbnailCache {
    fn drop(&mut self) {
        // Dropping the result receiver makes the worker's next `send` fail,
        // which is how it stops; dropping the request sender alone only ends
        // an idle worker, since requests already queued would still be
        // worked through. Then wait for it: a detached worker could hold the
        // last reference to the device, so the device would be destroyed at
        // some later moment on that thread, after `--validate` has read its
        // error count, or never.
        self.request_tx = None;
        self.result_rx = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn scene_picture_id(scene: &str) -> AssetId {
    AssetId::from_path(&format!("__scene_picture__/{scene}"))
}

/// Statistics about the thumbnail cache
#[derive(Debug, Clone, Copy)]
pub struct ThumbnailCacheStats {
    pub cached: usize,
    pub pending: usize,
}

/// Worker thread for thumbnail generation
fn thumbnail_worker(
    rx: mpsc::Receiver<ThumbnailRequest>,
    tx: mpsc::Sender<ThumbnailResult>,
    assets_root: PathBuf,
    gpu_ctx: Option<GpuThumbnailContext>,
) {
    use super::thumbnail_renderer::ThumbnailRenderer;

    // Lazily initialize the GPU renderer on first model request
    let mut renderer: Option<ThumbnailRenderer> = None;

    while let Ok(mut request) = rx.recv() {
        if let Some((at, pixels)) = request.new_picture.take() {
            let scene = request.path.to_string_lossy();
            if let Err(error) = scene_pictures::save(&scene, pixels, at) {
                eprintln!("The picture of {scene} was not saved: {error}");
            }
        }
        let result = generate_thumbnail(&request, &assets_root, &gpu_ctx, &mut renderer);
        // A failed send is the shutdown signal from `ThumbnailCache::drop`.
        if tx.send(result).is_err() {
            break;
        }
    }
}

/// Generate a thumbnail for an asset
fn generate_thumbnail(
    request: &ThumbnailRequest,
    assets_root: &Path,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    // Handle built-in primitives (paths like "__primitive__/Cube")
    let path_str = request.path.to_string_lossy();
    if path_str.starts_with("__primitive__/") {
        return generate_primitive_thumbnail(request.id, &path_str, gpu_ctx, renderer);
    }

    let full_path = assets_root.join(&request.path);

    match request.asset_type {
        AssetType::Texture => generate_texture_thumbnail(request.id, &full_path),
        AssetType::Model | AssetType::Mesh => {
            generate_model_thumbnail(request.id, &full_path, gpu_ctx, renderer)
        }
        AssetType::Animation => generate_anim_thumbnail(request.id, &full_path, gpu_ctx, renderer),
        AssetType::Material => generate_material_thumbnail(request.id, &full_path),
        AssetType::Scene => ThumbnailResult {
            id: request.id,
            image_data: scene_pictures::load(&path_str),
        },
        _ => ThumbnailResult {
            id: request.id,
            image_data: None,
        },
    }
}

/// Generate a 3D thumbnail for a built-in primitive mesh.
fn generate_primitive_thumbnail(
    id: AssetId,
    prim_path: &str,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    use crate::engine::assets::model_loader::{compute_bounding_sphere, LoadedMesh, Model};
    use crate::engine::rendering::rendering_3d::mesh::create_primitive;

    let Some((vertices, indices)) = create_primitive(prim_path) else {
        return ThumbnailResult {
            id,
            image_data: None,
        };
    };

    let (center, radius) = compute_bounding_sphere(&vertices);
    let (mut aabb_min, mut aabb_max) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
    for v in &vertices {
        let p = glam::Vec3::from(v.position);
        aabb_min = aabb_min.min(p);
        aabb_max = aabb_max.max(p);
    }

    let mesh = LoadedMesh {
        vertices,
        indices,
        material_index: None,
        center,
        radius,
        aabb_min,
        aabb_max,
        skinning: None,
    };

    let model = Model {
        meshes: vec![mesh],
        name: prim_path.to_string(),
        textures: Vec::new(),
        materials: Vec::new(),
        bones: Vec::new(),
        animations: Vec::new(),
    };

    generate_model_from_loaded(id, model, gpu_ctx, renderer)
}

/// Generate thumbnail for a texture asset
fn generate_texture_thumbnail(id: AssetId, path: &Path) -> ThumbnailResult {
    match image::open(path) {
        Ok(img) => {
            let thumb = img.resize_exact(
                THUMBNAIL_SIZE,
                THUMBNAIL_SIZE,
                image::imageops::FilterType::Triangle,
            );

            let rgba = thumb.to_rgba8();
            let size = [THUMBNAIL_SIZE as usize, THUMBNAIL_SIZE as usize];
            let image_data = RgbaImage::from_rgba_unmultiplied(size, rgba.as_raw());

            ThumbnailResult {
                id,
                image_data: Some(image_data),
            }
        }
        Err(e) => {
            log::warn!("Thumbnail: failed to load texture {:?}: {}", path, e);
            ThumbnailResult {
                id,
                image_data: None,
            }
        }
    }
}

/// Generate thumbnail for a model asset using 3D rendering.
///
/// Loads the model via load_model(), renders it offscreen with the GPU,
/// and falls back to a placeholder icon if rendering fails.
fn generate_model_thumbnail(
    id: AssetId,
    path: &Path,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    use super::thumbnail_renderer::ThumbnailRenderer;
    use crate::engine::assets::model_loader::load_model;

    let path_str = path.to_string_lossy();

    // Load the model geometry
    let model = match load_model(&path_str) {
        Ok(m) => m,
        Err(e) => {
            log::warn!("Thumbnail: failed to load model {:?}: {}", path, e);
            return ThumbnailResult {
                id,
                image_data: Some(create_model_icon_image()),
            };
        }
    };

    // Lazily initialize the GPU renderer
    if renderer.is_none() {
        if let Some(ctx) = gpu_ctx {
            match ThumbnailRenderer::new(ctx.clone_context()) {
                Ok(r) => {
                    log::info!("Thumbnail renderer initialized");
                    *renderer = Some(r);
                }
                Err(e) => {
                    log::warn!("Thumbnail: failed to initialize GPU renderer: {}", e);
                }
            }
        }
    }

    // Try GPU rendering
    if let Some(r) = renderer {
        match r.render_model(&model, THUMBNAIL_SIZE) {
            Ok(image_data) => {
                return ThumbnailResult {
                    id,
                    image_data: Some(image_data),
                };
            }
            Err(e) => {
                log::warn!("Thumbnail: GPU render failed for {:?}: {}", path, e);
            }
        }
    }

    // Fallback: placeholder icon
    ThumbnailResult {
        id,
        image_data: Some(create_model_icon_image()),
    }
}

/// Generate thumbnail for an animation asset.
///
/// Finds the sibling `.mesh` file (same stem), loads it, applies the first
/// frame of the animation as a skeletal pose, and renders a 3D thumbnail.
fn generate_anim_thumbnail(
    id: AssetId,
    anim_path: &Path,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    use crate::engine::assets::mesh_import::load_anim_binary;
    use crate::engine::assets::model_loader::load_model;

    // Find sibling .mesh file (same stem, different extension)
    let mesh_path = anim_path.with_extension("mesh");
    if !mesh_path.exists() {
        log::warn!("Thumbnail: no sibling .mesh for animation {:?}", anim_path);
        return ThumbnailResult {
            id,
            image_data: Some(create_model_icon_image()),
        };
    }

    // Load the mesh model (geometry + bones + skinning)
    let mesh_str = mesh_path.to_string_lossy();
    let mut model = match load_model(&mesh_str) {
        Ok(m) => m,
        Err(e) => {
            log::warn!(
                "Thumbnail: failed to load mesh for anim {:?}: {}",
                mesh_path,
                e
            );
            return ThumbnailResult {
                id,
                image_data: Some(create_model_icon_image()),
            };
        }
    };

    // Load the animation data
    let (_bone_names, clips) = match load_anim_binary(anim_path) {
        Ok(data) => data,
        Err(e) => {
            log::warn!("Thumbnail: failed to load anim {:?}: {}", anim_path, e);
            // Fall back to rendering the mesh in bind pose
            return generate_model_from_loaded(id, model, gpu_ctx, renderer);
        }
    };

    // Apply the first frame of the first clip if we have bones and skinning
    if let Some(clip) = clips.first() {
        if !model.bones.is_empty() {
            apply_first_frame_pose(&mut model, clip);
        }
    }

    generate_model_from_loaded(id, model, gpu_ctx, renderer)
}

/// Render thumbnail from an already-loaded model.
fn generate_model_from_loaded(
    id: AssetId,
    model: crate::engine::assets::model_loader::Model,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    use super::thumbnail_renderer::ThumbnailRenderer;

    // Lazily initialize the GPU renderer
    if renderer.is_none() {
        if let Some(ctx) = gpu_ctx {
            match ThumbnailRenderer::new(ctx.clone_context()) {
                Ok(r) => {
                    log::info!("Thumbnail renderer initialized");
                    *renderer = Some(r);
                }
                Err(e) => {
                    log::warn!("Thumbnail: failed to initialize GPU renderer: {}", e);
                }
            }
        }
    }

    if let Some(r) = renderer {
        match r.render_model(&model, THUMBNAIL_SIZE) {
            Ok(image_data) => {
                return ThumbnailResult {
                    id,
                    image_data: Some(image_data),
                };
            }
            Err(e) => {
                log::warn!("Thumbnail: GPU render failed: {}", e);
            }
        }
    }

    ThumbnailResult {
        id,
        image_data: Some(create_model_icon_image()),
    }
}

/// Apply the first frame of an animation clip to a model's vertices via CPU skinning.
fn apply_first_frame_pose(
    model: &mut crate::engine::assets::model_loader::Model,
    clip: &crate::engine::assets::model_loader::RawAnimationClip,
) {
    use glam::{Mat4, Quat, Vec3};

    let bone_count = model.bones.len();
    if bone_count == 0 {
        return;
    }

    // Derive rest-pose local transforms from inverse bind matrices.
    // Bones without animation channels keep their rest pose instead of
    // collapsing to identity (which would scatter the mesh).
    let mut local_transforms: Vec<Mat4> = (0..bone_count)
        .map(|i| {
            let bind_matrix = model.bones[i].inverse_bind_matrix.inverse();
            let parent_bind = model.bones[i]
                .parent_index
                .map(|p| model.bones[p].inverse_bind_matrix.inverse())
                .unwrap_or(Mat4::IDENTITY);
            parent_bind.inverse() * bind_matrix
        })
        .collect();

    // Override with the first keyframe for bones that have animation channels
    for channel in &clip.channels {
        if channel.bone_index >= bone_count {
            continue;
        }
        let t = channel
            .position_keys
            .first()
            .map(|k| k.1)
            .unwrap_or(Vec3::ZERO);
        let r = channel
            .rotation_keys
            .first()
            .map(|k| k.1)
            .unwrap_or(Quat::IDENTITY);
        let s = channel.scale_keys.first().map(|k| k.1).unwrap_or(Vec3::ONE);
        local_transforms[channel.bone_index] = Mat4::from_scale_rotation_translation(s, r, t);
    }

    // Compute world transforms by walking the parent hierarchy (bones are sorted parent-first)
    let mut world_transforms = vec![Mat4::IDENTITY; bone_count];
    for i in 0..bone_count {
        let local = local_transforms[i];
        world_transforms[i] = match model.bones[i].parent_index {
            Some(parent) => world_transforms[parent] * local,
            None => local,
        };
    }

    // Final skinning matrices: world_transform * inverse_bind_matrix
    let skin_matrices: Vec<Mat4> = (0..bone_count)
        .map(|i| world_transforms[i] * model.bones[i].inverse_bind_matrix)
        .collect();

    // Apply skinning to each mesh that has skinning data
    for mesh in &mut model.meshes {
        let skinning = match &mesh.skinning {
            Some(s) => s,
            None => continue,
        };

        for (vi, vertex) in mesh.vertices.iter_mut().enumerate() {
            let bone_data = &skinning[vi];
            let pos = Vec3::from(vertex.position);
            let norm = Vec3::from(vertex.normal);

            let mut skinned_pos = Vec3::ZERO;
            let mut skinned_norm = Vec3::ZERO;

            for j in 0..4 {
                let w = bone_data.weights[j];
                if w < 1e-6 {
                    continue;
                }
                let idx = bone_data.joints[j] as usize;
                if idx >= bone_count {
                    continue;
                }
                let m = skin_matrices[idx];
                skinned_pos += w * m.transform_point3(pos);
                skinned_norm += w * m.transform_vector3(norm);
            }

            vertex.position = skinned_pos.into();
            let len = skinned_norm.length();
            if len > 1e-6 {
                vertex.normal = (skinned_norm / len).into();
            }
        }

        // Recompute bounding sphere after skinning
        let (center, radius) =
            crate::engine::assets::model_loader::compute_bounding_sphere(&mesh.vertices);
        mesh.center = center;
        mesh.radius = radius;
    }
}

/// Generate thumbnail for a material asset.
///
/// If the material has an albedo texture, display it as the thumbnail.
/// Otherwise, render a colored swatch using the base_color_factor.
fn generate_material_thumbnail(id: AssetId, path: &Path) -> ThumbnailResult {
    use crate::engine::assets::asset_source::AssetFiles;
    use crate::engine::assets::mesh_import::MaterialDefinition;

    let folder = AssetFiles::in_folder(path.parent().unwrap_or(Path::new("")));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mat = match MaterialDefinition::read(&folder, &name) {
        Ok(m) => m,
        Err(e) => {
            log::warn!("Thumbnail: failed to load material {:?}: {}", path, e);
            return ThumbnailResult {
                id,
                image_data: None,
            };
        }
    };

    // Try albedo texture first (resolve relative to material file's directory)
    if !mat.albedo_texture.is_empty() {
        if let Some(parent) = path.parent() {
            let tex_path = parent.join(&mat.albedo_texture);
            if tex_path.exists() {
                if let Ok(img) = image::open(&tex_path) {
                    let thumb = img.resize_exact(
                        THUMBNAIL_SIZE,
                        THUMBNAIL_SIZE,
                        image::imageops::FilterType::Triangle,
                    );
                    let rgba = thumb.to_rgba8();
                    let size = [THUMBNAIL_SIZE as usize, THUMBNAIL_SIZE as usize];
                    return ThumbnailResult {
                        id,
                        image_data: Some(RgbaImage::from_rgba_unmultiplied(size, rgba.as_raw())),
                    };
                }
            }
        }
    }

    // Fallback: solid color swatch from base_color_factor
    let [r, g, b, a] = mat.base_color_factor;
    let color = [
        (r * 255.0) as u8,
        (g * 255.0) as u8,
        (b * 255.0) as u8,
        (a * 255.0) as u8,
    ];
    ThumbnailResult {
        id,
        image_data: Some(create_placeholder_image(THUMBNAIL_SIZE, color)),
    }
}

/// Create a placeholder image
fn create_placeholder_image(size: u32, color: [u8; 4]) -> RgbaImage {
    let pixel_count = (size * size) as usize;
    let mut rgba_data = Vec::with_capacity(pixel_count * 4);
    for _ in 0..pixel_count {
        rgba_data.extend_from_slice(&color);
    }

    RgbaImage::from_rgba_unmultiplied([size as usize, size as usize], &rgba_data)
}

/// Create a model icon placeholder image (fallback when GPU rendering unavailable)
fn create_model_icon_image() -> RgbaImage {
    let size = THUMBNAIL_SIZE as usize;
    let bg: [u8; 4] = [40, 40, 40, 255];
    let fg: [u8; 4] = [100, 150, 220, 255];
    let mut rgba_data = Vec::with_capacity(size * size * 4);
    for _ in 0..(size * size) {
        rgba_data.extend_from_slice(&bg);
    }

    let center = size / 2;
    let cube_size = size / 3;
    let put = |data: &mut Vec<u8>, x: usize, y: usize, c: [u8; 4]| {
        let i = (y * size + x) * 4;
        data[i..i + 4].copy_from_slice(&c);
    };

    for i in 0..cube_size {
        put(
            &mut rgba_data,
            center - cube_size / 2 + i,
            center - cube_size / 2,
            fg,
        );
        put(
            &mut rgba_data,
            center - cube_size / 2 + i,
            center + cube_size / 2,
            fg,
        );
        put(
            &mut rgba_data,
            center - cube_size / 2,
            center - cube_size / 2 + i,
            fg,
        );
        put(
            &mut rgba_data,
            center + cube_size / 2,
            center - cube_size / 2 + i,
            fg,
        );
    }

    RgbaImage::from_rgba_unmultiplied([size, size], &rgba_data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn dropping_the_cache_does_not_work_through_the_backlog() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        assert!(
            content.join("textures/sprite.png").is_file(),
            "fixture missing; the worker would skip the backlog instantly and the test would pass without the fix"
        );
        let cache = ThumbnailCache::new(content, None);
        let tx = cache.request_tx.as_ref().expect("request channel");
        for id in 0..BACKLOG {
            let request = ThumbnailRequest {
                id: AssetId(id),
                path: PathBuf::from("textures/sprite.png"),
                asset_type: AssetType::Texture,
                new_picture: None,
            };
            tx.send(request).expect("worker alive");
        }

        let started = Instant::now();
        drop(cache);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// Decoding this many 580 KB PNGs takes about 30 s on the agent machine.
    const BACKLOG: u64 = 5_000;
}
