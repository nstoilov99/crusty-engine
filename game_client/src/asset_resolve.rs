//! Scene asset resolution shared by the editor and standalone builds.
//!
//! After a scene loads, `MeshRenderer` components only carry asset *paths*.
//! These helpers load the referenced meshes onto the GPU, sync material slots
//! from `.mesh.ron` sidecars, and load the materials into the store that
//! `render_loop::prepare_mesh_data` looks them up in.

use hecs::World;
use rust_engine::assets::AssetManager;
use rust_engine::engine::assets::mesh_import::load_material_ron;
use rust_engine::engine::ecs::components::MeshRenderer;
use rust_engine::engine::rendering::rendering_3d::{Material, MaterialInstanceDef, MaterialStore};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use vulkano::image::view::ImageView;

/// Whether the mesh's sidecar names the materials, because the entity does not.
fn needs_sidecar(mr: &MeshRenderer) -> bool {
    !mr.mesh_path.is_empty()
        && !mr.mesh_path.starts_with("__primitive__/")
        && mr.material_paths.iter().all(|p| p.is_empty())
}

/// Mesh and material paths that entities name and that are not loaded, and the
/// meshes whose sidecar has yet to name an entity's materials. Leaves out
/// `known`, and allocates nothing if there is no other. Streamed cells are left
/// out too: the streamer loads and evicts their meshes, which have no materials.
#[cfg(not(feature = "editor"))]
pub fn unresolved_paths<T>(
    world: &World,
    meshes: &rust_engine::engine::rendering::rendering_3d::MeshManager<T>,
    has_material: impl Fn(&str) -> bool,
    known: &std::collections::HashSet<String>,
) -> std::collections::HashSet<String> {
    use rust_engine::engine::world::StreamedCell;
    let mut unresolved = std::collections::HashSet::new();
    let mut renderers = world.query::<&MeshRenderer>().without::<&StreamedCell>();
    for (_entity, mr) in renderers.iter() {
        let loaded = meshes.first_index_for_path(&mr.mesh_path).is_some();
        let mesh = (!loaded || needs_sidecar(mr)).then_some(&mr.mesh_path);
        let materials = mr.material_paths.iter();
        let materials = materials.filter(|p| !has_material(p));
        unresolved.extend(
            mesh.into_iter()
                .chain(materials)
                .filter(|p| !p.is_empty() && !known.contains(*p))
                .cloned(),
        );
    }
    unresolved
}

/// Resolve `mesh_path` to `mesh_index` for all MeshRenderer components.
///
/// Loads meshes via the AssetManager if they aren't already uploaded.
/// Also auto-adapts `material_paths` from the `.mesh.ron` sidecar when a
/// mesh is first resolved.
pub fn resolve_mesh_paths(world: &mut World, asset_manager: &Arc<AssetManager>) {
    // Collect paths that need resolving
    let mut paths_to_load: Vec<String> = Vec::new();
    for (_entity, mr) in world.query_mut::<&MeshRenderer>() {
        if !mr.mesh_path.is_empty() {
            let meshes = asset_manager.meshes.read();
            if meshes.first_index_for_path(&mr.mesh_path).is_none() {
                paths_to_load.push(mr.mesh_path.clone());
            }
        }
    }

    // Load unique paths
    paths_to_load.sort();
    paths_to_load.dedup();
    for path in &paths_to_load {
        if let Err(e) = asset_manager.load_model_gpu(path) {
            log::warn!("Failed to load mesh '{}': {}", path, e);
        }
    }

    // Collect mesh paths that need material slot sync from sidecar.
    // This includes newly loaded paths AND any resolved meshes whose
    // material_paths are still empty (e.g. after re-import).
    let mut sidecars: Vec<String> = paths_to_load.clone();
    for (_entity, mr) in world.query_mut::<&MeshRenderer>() {
        if needs_sidecar(mr) {
            sidecars.push(mr.mesh_path.clone());
        }
    }
    sidecars.sort();
    sidecars.dedup();

    // Load sidecar material slot info
    let mut sidecar_slots: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(content_root) = rust_engine::engine::assets::asset_source::content_root_path() {
        for path in &sidecars {
            let mesh_fs_path = content_root.join(path);
            if let Ok(meta) =
                rust_engine::engine::assets::mesh_import::load_mesh_sidecar(&mesh_fs_path)
            {
                // Material paths in sidecar are relative to the mesh file's directory.
                // Convert them to content-relative paths.
                let mesh_dir = std::path::Path::new(path)
                    .parent()
                    .unwrap_or(std::path::Path::new(""));
                let mat_paths: Vec<String> = meta
                    .material_slots
                    .iter()
                    .map(|s| {
                        if s.material_path.is_empty() {
                            String::new()
                        } else {
                            mesh_dir
                                .join(&s.material_path)
                                .to_string_lossy()
                                .replace('\\', "/")
                        }
                    })
                    .collect();
                if !mat_paths.is_empty() {
                    sidecar_slots.insert(path.clone(), mat_paths);
                }
            }
        }
    }

    // Resolve indices and sync material slots
    let meshes = asset_manager.meshes.read();
    for (_entity, mr) in world.query_mut::<&mut MeshRenderer>() {
        if !mr.mesh_path.is_empty() {
            if let Some(idx) = meshes.first_index_for_path(&mr.mesh_path) {
                mr.mesh_index = idx;
            }
            // Auto-adapt material_paths from sidecar when all slots are empty
            if let Some(slots) = sidecar_slots.get(&mr.mesh_path) {
                let all_empty = mr.material_paths.iter().all(|p| p.is_empty());
                if all_empty || mr.material_paths.len() != slots.len() {
                    mr.material_paths = slots.clone();
                }
            }
        }
    }
}

/// Loads the `.material` / `.matinst` files that entities name into `store`:
/// new ones, and those whose files have changed. Returns what went wrong.
pub fn resolve_materials(
    world: &World,
    asset_manager: &AssetManager,
    store: &mut MaterialStore,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut paths = BTreeSet::new();
    for (_entity, mr) in world.query::<&MeshRenderer>().iter() {
        let materials = mr.material_paths.iter();
        for path in materials.filter(|p| !p.is_empty()) {
            store.remember(path);
            if !store.is_current(path) && !paths.contains(path) {
                paths.insert(path.clone());
            }
        }
    }
    let content_root = rust_engine::engine::assets::asset_source::content_root_path();
    let Some(content_root) = content_root else {
        return errors;
    };
    for path in &paths {
        let mut files = Vec::new();
        let material = load_material(
            &content_root,
            path,
            asset_manager,
            store.fallback(),
            &mut files,
            &mut errors,
        )
        .inspect(|_| println!("✅ Loaded material: {path}"))
        .inspect_err(|e| errors.push(format!("Failed to load material '{path}': {e}")))
        .ok();
        store.insert(path, material, files);
    }
    // Also without a new one: the last table may have failed.
    match store.update() {
        Ok(without) if !without.is_empty() => errors.push(format!(
            "{} textures is the most, so these materials have none: {}",
            MaterialStore::MAX_TEXTURES,
            without.join(", ")
        )),
        Ok(_) => {}
        Err(e) => errors.push(format!(
            "Failed to upload the materials, so the old ones stay in use: {e}"
        )),
    }
    errors
}

/// Reads one material. `files` gets every file it depends on, also after an
/// error: a change to any of them is a reason to try again. `errors` gets the
/// textures that the fallback's stand in for.
fn load_material(
    content_root: &Path,
    path: &str,
    asset_manager: &AssetManager,
    fallback: &Material,
    files: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Result<Material, Box<dyn std::error::Error>> {
    let path = path.replace('\\', "/");
    if path.ends_with(".material.ron") || path.ends_with(".matinst.ron") {
        eprintln!(
            "Legacy '.ron'-suffixed material path: {path} — rename via tools/migrate_asset_extensions"
        );
    }
    files.push(path.clone());
    // An instance has the textures of its base, and factors of its own.
    let instance = if path.ends_with(".matinst") || path.ends_with(".matinst.ron") {
        Some(MaterialInstanceDef::load(&content_root.join(&path))?)
    } else {
        None
    };
    let base = match &instance {
        Some(instance) => {
            let base = instance.base_material.replace('\\', "/");
            files.push(base.clone());
            base
        }
        None => path,
    };
    let def = load_material_ron(&content_root.join(&base))?;

    // Textures are named relative to the material's file.
    let dir = Path::new(&base).parent().unwrap_or(Path::new(""));
    let mut texture = |name: &str, fallback: &Arc<ImageView>| {
        if name.is_empty() {
            return fallback.clone();
        }
        let file = dir.join(name).to_string_lossy().replace('\\', "/");
        let view = asset_manager.textures.load(&file).map(|t| t.get_arc());
        files.push(file);
        view.unwrap_or_else(|e| {
            errors.push(format!("Failed to load texture '{name}' of '{base}': {e}"));
            fallback.clone()
        })
    };
    let material = Material {
        albedo: texture(&def.albedo_texture, &fallback.albedo),
        normal: texture(&def.normal_texture, &fallback.normal),
        metallic_roughness: texture(
            &def.metallic_roughness_texture,
            &fallback.metallic_roughness,
        ),
        ao: texture(&def.ao_texture, &fallback.ao),
        base_color_factor: def.base_color_factor,
        metallic_factor: def.metallic_factor,
        roughness_factor: def.roughness_factor,
        emissive_factor: def.emissive_factor,
    };
    Ok(match instance {
        Some(instance) => Material {
            base_color_factor: instance.base_color_factor,
            metallic_factor: instance.metallic_factor,
            roughness_factor: instance.roughness_factor,
            emissive_factor: instance.emissive_factor,
            ..material
        },
        None => material,
    })
}

#[cfg(all(test, not(feature = "editor")))]
mod tests {
    use super::*;
    use rust_engine::engine::rendering::rendering_3d::MeshManager;
    use rust_engine::engine::world::StreamedCell;

    #[test]
    fn what_is_spawned_later_is_missing_until_it_is_loaded() {
        let mut world = World::new();
        let mut meshes: MeshManager<u32> = MeshManager::new();
        let none = Default::default();
        meshes.insert_streamed("__primitive__/cube", vec![1]);
        let renderer = |mesh: &str, materials: &[&str]| MeshRenderer {
            mesh_path: mesh.to_string(),
            material_paths: materials.iter().map(|m| m.to_string()).collect(),
            ..Default::default()
        };
        // Neither an unset mesh nor an unset material is missing.
        world.spawn((renderer("__primitive__/cube", &[""]),));
        world.spawn((renderer("", &[]),));
        assert!(unresolved_paths(&world, &meshes, |_| false, &none).is_empty());

        world.spawn((renderer("hero.mesh", &["hero.material"]),));
        let missing = unresolved_paths(&world, &meshes, |_| false, &none);
        assert_eq!(missing.len(), 2);
        assert!(missing.contains("hero.mesh") && missing.contains("hero.material"));
        assert!(unresolved_paths(&world, &meshes, |_| false, &missing).is_empty());

        meshes.insert_streamed("hero.mesh", vec![2]);
        let missing = unresolved_paths(&world, &meshes, |_| false, &none);
        assert!(!missing.contains("hero.mesh"));

        // The streamer looks after its cells.
        let coord = glam::IVec2::ZERO;
        world.spawn((renderer("cell.mesh", &[]), StreamedCell { coord }));
        let missing = unresolved_paths(&world, &meshes, |_| false, &none);
        assert!(!missing.contains("cell.mesh"));

        // Loaded, but its materials are still to be read from the sidecar.
        world.spawn((renderer("hero.mesh", &[]),));
        assert!(unresolved_paths(&world, &meshes, |_| false, &none).contains("hero.mesh"));
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    #[test]
    fn a_missing_texture_is_the_fallback_and_is_waited_for() {
        let renderer = match rust_engine::Renderer::new_headless([64, 48], false) {
            Ok(renderer) => renderer,
            Err(e) => {
                let required = std::env::var_os("CRUSTY_REQUIRE_GPU_TESTS").is_some();
                assert!(!required, "CRUSTY_REQUIRE_GPU_TESTS is set, but: {e}");
                return eprintln!("skipping: {e}");
            }
        };
        let asset_manager = AssetManager::new(&renderer.gpu);
        let view = || {
            use rust_engine::engine::rendering::rendering_3d::material::solid_texture;
            let format = vulkano::format::Format::R8G8B8A8_UNORM;
            solid_texture(&renderer.gpu, [255; 4], format).expect("a texture")
        };
        let fallback = Material {
            albedo: view(),
            normal: view(),
            metallic_roughness: view(),
            ao: view(),
            base_color_factor: [1.0; 4],
            metallic_factor: 1.0,
            roughness_factor: 0.5,
            emissive_factor: [0.0; 3],
        };
        let root = std::env::temp_dir().join(format!("crusty_materials_{}", std::process::id()));
        std::fs::create_dir_all(root.join("walls")).expect("a directory");
        rust_engine::assets::asset_source::init_filesystem_if_unset(root.clone());
        let write = |file: &str, text: &str| std::fs::write(root.join(file), text).expect(file);
        write(
            "walls/brick.material",
            r#"(name: "brick", base_color_factor: (1.0, 0.0, 0.0, 1.0), metallic_factor: 0.0,
                roughness_factor: 0.9, albedo_texture: "gone.png", normal_texture: "",
                metallic_roughness_texture: "", ao_texture: "")"#,
        );
        write(
            "wet.matinst",
            r#"(base_material: "walls\\brick.material", roughness_factor: 0.1)"#,
        );
        write("broken.material", "(name: ");
        let load = |path: &str| {
            let mut files = Vec::new();
            let mut errors = Vec::new();
            let material = load_material(
                &root,
                path,
                &asset_manager,
                &fallback,
                &mut files,
                &mut errors,
            );
            (material, files, errors)
        };

        let (brick, files, errors) = load("walls\\brick.material");
        let brick = brick.expect("a material");
        assert!(errors.len() == 1 && errors[0].contains("gone.png"));
        assert_eq!(files, ["walls/brick.material", "walls/gone.png"]);
        assert!(Arc::ptr_eq(&brick.albedo, &fallback.albedo));
        assert_eq!(brick.base_color_factor, [1.0, 0.0, 0.0, 1.0]);

        // An instance takes nothing but the textures from its base.
        let (wet, files, _) = load("wet.matinst");
        let wet = wet.expect("a material");
        assert_eq!(
            files,
            ["wet.matinst", "walls/brick.material", "walls/gone.png"]
        );
        assert_eq!(wet.base_color_factor, [1.0; 4]);
        assert_eq!(wet.roughness_factor, 0.1);

        let (broken, files, _) = load("broken.material");
        assert!(broken.is_err());
        assert_eq!(files, ["broken.material"]);
        std::fs::remove_dir_all(&root).expect("removed");
    }
}
