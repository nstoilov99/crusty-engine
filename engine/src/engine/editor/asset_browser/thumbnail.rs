//! Thumbnail cache for asset browser
//!
//! Provides async thumbnail generation with memory and disk caching.
//! Model thumbnails are rendered as 3D previews on a background thread
//! using an offscreen GPU render pass.

use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::model_loader::read_model;
use crate::engine::assets::{AssetId, AssetMetadata, AssetType};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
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
    meshes: Arc<[String]>,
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
    mesh_revision: u64,
    meshes: Arc<[String]>,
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
            mesh_revision: 0,
            meshes: Arc::default(),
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

    /// Imports report the meshes inside source files after the directory scan.
    /// Retry clips that had no character yet, including requests still in flight.
    pub(super) fn sync_meshes(&mut self, registry: &super::AssetRegistry) {
        if self.mesh_revision == registry.revision() {
            return;
        }
        self.mesh_revision = registry.revision();
        let meshes = registry.mesh_names();
        if self.meshes.as_ref() != meshes {
            self.meshes = meshes.into();
            for clip in registry
                .all()
                .filter(|a| a.asset_type == AssetType::Animation)
            {
                self.renew(clip);
            }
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
            meshes: self.meshes.clone(),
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
            meshes: Arc::default(),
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

    /// Make a new picture of an asset that has one. The old one shows until then.
    #[cfg(feature = "editor")]
    pub fn renew(&mut self, asset: &AssetMetadata) {
        if self.crusty_ids.contains_key(&asset.id) || !self.is_unknown(asset.id) {
            self.missing.remove(&asset.id);
            self.request_thumbnail(asset);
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
            generate_model_thumbnail(request.id, assets_root, &path_str, gpu_ctx, renderer)
        }
        AssetType::Animation => {
            match posed_model(assets_root, &path_str, request.meshes.to_vec()) {
                Some(model) => generate_model_from_loaded(request.id, model, gpu_ctx, renderer),
                None => ThumbnailResult {
                    id: request.id,
                    image_data: None,
                },
            }
        }
        AssetType::Material => generate_material_thumbnail(request.id, assets_root, &path_str),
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
        levels: None,
    };

    let model = Model {
        meshes: vec![mesh],
        name: prim_path.to_string(),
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
            let thumb = img.resize(
                THUMBNAIL_SIZE,
                THUMBNAIL_SIZE,
                image::imageops::FilterType::Triangle,
            );

            let mut rgba = image::RgbaImage::new(THUMBNAIL_SIZE, THUMBNAIL_SIZE);
            image::imageops::replace(
                &mut rgba,
                &thumb.to_rgba8(),
                i64::from((THUMBNAIL_SIZE - thumb.width()) / 2),
                i64::from((THUMBNAIL_SIZE - thumb.height()) / 2),
            );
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
/// Leave missing previews to the browser’s type icon.
fn generate_model_thumbnail(
    id: AssetId,
    assets_root: &Path,
    path: &str,
    gpu_ctx: &Option<super::thumbnail_renderer::GpuThumbnailContext>,
    renderer: &mut Option<super::thumbnail_renderer::ThumbnailRenderer>,
) -> ThumbnailResult {
    match read_model(&AssetFiles::in_folder(assets_root), path) {
        Ok(model) => generate_model_from_loaded(id, model, gpu_ctx, renderer),
        Err(e) => {
            log::warn!("Thumbnail: {e}");
            ThumbnailResult {
                id,
                image_data: None,
            }
        }
    }
}

/// Use the same character choice, bone remapping and sampling as the clip
/// editor. A clip need not have a mesh of the same name beside it.
fn posed_model(
    root: &Path,
    path: &str,
    meshes: Vec<String>,
) -> Option<crate::engine::assets::model_loader::Model> {
    use super::super::asset_docs::ClipDoc;
    let files = AssetFiles::in_folder(root);
    let mut doc = ClipDoc::open(files.clone(), path).ok()?;
    doc.scrub(doc.length() * 0.25);
    doc.tick((0, || meshes));
    let preview = doc.preview;
    let mut model = read_model(&files, preview.mesh.as_deref()?).ok()?;
    apply_pose(&mut model, &preview.skeleton?.palette);
    Some(model)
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
        image_data: None,
    }
}

fn apply_pose(
    model: &mut crate::engine::assets::model_loader::Model,
    skin_matrices: &[glam::Mat4],
) {
    use glam::Vec3;
    let bone_count = skin_matrices.len();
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
    }
}

/// Generate thumbnail for a material asset.
///
/// Project the albedo onto a lit sphere so it reads differently from a texture.
fn generate_material_thumbnail(id: AssetId, root: &Path, path: &str) -> ThumbnailResult {
    use super::super::asset_docs::{MaterialDoc, TextureSlot};
    let Ok(doc) = MaterialDoc::open(AssetFiles::in_folder(root), path) else {
        return ThumbnailResult {
            id,
            image_data: None,
        };
    };
    let mat = doc.factors();
    let texture = doc.texture(TextureSlot::BaseColor);
    let albedo = (!texture.is_empty())
        .then(|| image::open(root.join(texture)).ok())
        .flatten()
        .map(|texture| {
            texture
                .thumbnail(THUMBNAIL_SIZE * 2, THUMBNAIL_SIZE)
                .into_rgba8()
        });
    let image = material_sphere(mat.base_color, mat.roughness, albedo.as_ref());
    ThumbnailResult {
        id,
        image_data: Some(image),
    }
}

fn material_sphere(
    base: [f32; 4],
    roughness: f32,
    texture: Option<&image::RgbaImage>,
) -> RgbaImage {
    use glam::Vec3;
    use std::f32::consts::PI;

    let light = Vec3::new(-0.5, -0.7, 0.6).normalize();
    let halfway = (light + Vec3::Z).normalize();
    let gloss = 1.0 - roughness.clamp(0.0, 1.0);
    let half = THUMBNAIL_SIZE as f32 * 0.5;
    let coord = |n: u32| (n as f32 + 0.5 - half) / (half * 0.86);
    let image = image::RgbaImage::from_fn(THUMBNAIL_SIZE, THUMBNAIL_SIZE, |x, y| {
        let (x, y) = (coord(x), coord(y));
        let z2 = 1.0 - x * x - y * y;
        if z2 <= 0.0 {
            return image::Rgba([0; 4]);
        }
        let normal = Vec3::new(x, y, z2.sqrt());
        let diffuse = 0.14 + 0.84 * normal.dot(light).max(0.0);
        let highlight =
            normal.dot(halfway).max(0.0).powf(12.0 + 100.0 * gloss) * (0.12 + gloss * 0.62);
        let rim = 0.16 * (1.0 - normal.z).powi(3);
        let sample = texture.map(|tex| {
            let u = (0.5 + x.atan2(normal.z) / PI) * (tex.width() - 1) as f32;
            let v = (0.5 + y.asin() / PI) * (tex.height() - 1) as f32;
            tex.get_pixel(u as u32, v as u32)
        });
        let channel = |i: usize| {
            let albedo = sample.map_or(1.0, |p| (p[i] as f32 / 255.0).powf(2.2));
            let linear = diffuse * base[i] * albedo + highlight + rim;
            (linear.powf(1.0 / 2.2) * 255.0) as u8
        };
        image::Rgba([channel(0), channel(1), channel(2), 255])
    });
    let edge = THUMBNAIL_SIZE as usize;
    RgbaImage {
        size: [edge, edge],
        rgba: image.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn standalone_clip_can_borrow_a_character() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        let mut browser = super::super::AssetBrowserPanel::new(root.clone(), None);
        browser.process_rescan();
        let contents = crate::engine::assets::import::Contents {
            has_mesh: true,
            ..Default::default()
        };
        browser
            .registry
            .set_imports([("Defeated.fbx".into(), contents)].into());
        browser.process_rescan();
        let meshes = browser.thumbnails.meshes.to_vec();
        let character = posed_model(&root, "anims/Walking.anim", meshes).expect("walking pose");
        assert!(!character.meshes.is_empty());
    }

    #[test]
    fn instances_use_their_own_tint_and_textures_keep_their_shape() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        let instance = generate_material_thumbnail(AssetId(1), &root, "models/Duck_red.matinst")
            .image_data
            .expect("red duck");
        let center = (64 * 128 + 64) * 4;
        assert!(instance.rgba[center] > instance.rgba[center + 1]);
        let texture =
            generate_texture_thumbnail(AssetId(2), &root.join("textures/idle_animation.png"))
                .image_data
                .expect("strip");
        assert!(texture
            .rgba
            .as_chunks::<{ 128 * 4 }>()
            .0
            .iter()
            .take(48)
            .flatten()
            .all(|v| *v == 0));
        assert!(texture.rgba.iter().any(|v| *v > 0));
    }

    #[test]
    fn material_has_a_silhouette_and_light() {
        let image = material_sphere([1.0; 4], 0.5, None);
        let pixel = |x, y| (y * image.size[0] + x) * 4usize;
        assert_eq!(image.rgba[3], 0);
        assert_eq!(image.rgba[pixel(64usize, 64usize) + 3], 255);
        assert!(image.rgba[pixel(40, 40)] > image.rgba[pixel(88, 88)]);
    }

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
                meshes: Arc::default(),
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
