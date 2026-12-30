//! Scene asset resolution shared by the editor and standalone builds.
//!
//! After a scene loads, `MeshRenderer` components only carry asset *paths*.
//! These helpers load the referenced meshes onto the GPU, read what their
//! `.import` files say about materials, and load the materials into the store that
//! `render_loop::prepare_mesh_data` looks them up in.

use hecs::World;
use rust_engine::assets::AssetManager;
#[cfg(feature = "editor")]
use rust_engine::engine::assets::asset_source::content_key;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::import::ImportFile;
use rust_engine::engine::assets::mesh_import::MaterialDefinition;
use rust_engine::engine::assets::texture::Holds;
use rust_engine::engine::ecs::components::{MeshRenderer, ModelMaterials};
use rust_engine::engine::rendering::rendering_3d::{Material, MaterialInstanceDef, MaterialStore};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use vulkano::image::view::ImageView;

/// Whether the materials of the mesh itself have yet to be read from its file.
fn needs_own(mr: &MeshRenderer) -> bool {
    !mr.mesh_path.is_empty()
        && !mr.mesh_path.starts_with("__primitive__/")
        && mr.own_materials().is_none()
}

/// Mesh and material paths that entities name and that are not loaded, and the
/// meshes whose own materials have yet to be read. Leaves out
/// `known`, and allocates nothing if there is no other. The meshes of streamed cells
/// are left out too: the streamer loads and evicts them. `has_material` is asked for
/// every material that an entity names.
#[cfg(not(feature = "editor"))]
pub fn unresolved_paths<T>(
    world: &World,
    meshes: &rust_engine::engine::rendering::rendering_3d::MeshManager<T>,
    mut has_material: impl FnMut(&str) -> bool,
    known: &std::collections::HashSet<String>,
) -> std::collections::HashSet<String> {
    use rust_engine::engine::world::StreamedCell;
    let mut unresolved = std::collections::HashSet::new();
    let mut renderers = world.query::<(&MeshRenderer, Option<&StreamedCell>)>();
    for (_entity, (mr, cell)) in renderers.iter() {
        let loaded = cell.is_some() || meshes.first_index_for_path(&mr.mesh_path).is_some();
        let own = cell.is_none() && mr.names_no_material() && needs_own(mr);
        let mesh = (!loaded || own).then_some(&mr.mesh_path);
        let materials = mr.materials().iter();
        let materials = materials.filter(|p| !p.is_empty() && !has_material(p));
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
/// Also gives each what the `.import` file of its mesh says about materials.
/// Returns what went wrong.
///
/// `failed` has the meshes that could not be loaded, each with its error. They are not
/// tried again until the caller takes them out: an import can take long.
pub fn resolve_mesh_paths(
    world: &mut World,
    asset_manager: &Arc<AssetManager>,
    failed: &mut BTreeMap<String, String>,
) -> Vec<String> {
    // Collect paths that need resolving
    let mut paths_to_load: Vec<String> = Vec::new();
    for (_entity, mr) in world.query_mut::<&MeshRenderer>() {
        if !mr.mesh_path.is_empty() && !failed.contains_key(&mr.mesh_path) {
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
            failed.insert(path.clone(), format!("Failed to load mesh '{path}': {e}"));
        }
    }
    let mut errors: Vec<String> = failed.values().cloned().collect();

    read_own_materials(world, &AssetFiles::game(), &mut errors);

    let meshes = asset_manager.meshes.read();
    for (_entity, mr) in world.query_mut::<&mut MeshRenderer>() {
        if !mr.mesh_path.is_empty() {
            if let Some(idx) = meshes.first_index_for_path(&mr.mesh_path) {
                mr.mesh_index = idx;
            }
        }
    }
    errors
}

/// Gives each renderer what its mesh says about materials, where that is not known.
fn read_own_materials(world: &mut World, files: &AssetFiles, errors: &mut Vec<String>) {
    let mut unread: BTreeSet<String> = BTreeSet::new();
    for (_entity, mr) in world.query_mut::<&MeshRenderer>() {
        if needs_own(mr) && !unread.contains(&mr.mesh_path) {
            unread.insert(mr.mesh_path.clone());
        }
    }

    let mut own_materials: HashMap<String, Arc<ModelMaterials>> = HashMap::new();
    for path in unread {
        match ImportFile::read(files, &path) {
            Ok(import) => {
                let slots = import.materials.into_iter();
                let materials = ModelMaterials {
                    mesh_path: path.clone(),
                    material_paths: slots.map(|slot| slot.material_path).collect(),
                };
                own_materials.insert(path, Arc::new(materials));
            }
            Err(e) => errors.push(format!("Failed to load the materials of '{path}': {e}")),
        }
    }
    for (_entity, mr) in world.query_mut::<&mut MeshRenderer>() {
        if let Some(own) = own_materials.get(&mr.mesh_path) {
            mr.model_materials = Some(own.clone());
        }
    }
}

/// The `.import` file at this path was written, so what its mesh says about
/// materials is read again.
#[cfg(feature = "editor")]
pub fn import_file_changed(world: &mut World, file: &str) {
    let changed = content_key(file);
    for (_entity, mr) in world.query_mut::<&mut MeshRenderer>() {
        let read = mr.model_materials.is_some();
        if read && content_key(&ImportFile::path(&mr.mesh_path)) == changed {
            mr.model_materials = None;
        }
    }
}

/// Loads the `.material` / `.matinst` files that entities name into `store`:
/// new ones, and those whose files have changed. Those that nobody names any more leave
/// it after a while. Returns what went wrong.
pub fn resolve_materials(
    world: &World,
    asset_manager: &AssetManager,
    store: &mut MaterialStore,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut paths = BTreeSet::new();
    for (_entity, mr) in world.query::<&MeshRenderer>().iter() {
        let materials = mr.materials().iter();
        for path in materials.filter(|p| !p.is_empty()) {
            if !store.want(path) && !paths.contains(path) {
                paths.insert(path.clone());
            }
        }
    }
    let fallback = store.fallback().clone();
    for path in &paths {
        let mut files = Vec::new();
        let missing = &mut || store.missing();
        let material = load_material(
            path,
            asset_manager,
            &fallback,
            missing,
            &mut files,
            &mut errors,
        )
        .inspect(|_| println!("✅ Loaded material: {path}"))
        .inspect_err(|e| errors.push(format!("Failed to load material '{path}': {e}")))
        .ok();
        store.insert(path, material, files);
    }
    errors.extend(update_materials(store));
    errors
}

/// Once in every frame, after `store` was asked for everything that entities name.
/// Returns what went wrong.
pub fn update_materials(store: &mut MaterialStore) -> Option<String> {
    match store.update() {
        Ok(without) if !without.is_empty() => Some(format!(
            "{} textures is the most, so these materials have none: {}",
            MaterialStore::MAX_TEXTURES,
            without.join(", ")
        )),
        Ok(_) => None,
        Err(e) => Some(format!(
            "Failed to upload the materials, so the old ones stay in use: {e}"
        )),
    }
}

/// Reads one material. `files` gets every file it depends on, also after an
/// error: a change to any of them is a reason to try again. `errors` gets the
/// textures that `fallback`'s stand in for, or for an albedo what `missing` gives.
fn load_material(
    path: &str,
    asset_manager: &AssetManager,
    fallback: &Material,
    missing: &mut dyn FnMut() -> Arc<ImageView>,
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
        Some(MaterialInstanceDef::read(&AssetFiles::game(), &path)?)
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
    let def = MaterialDefinition::read(&AssetFiles::game(), &base)?;

    let mut load = |texture: Option<(String, Holds)>, fallback: &Arc<ImageView>| {
        let Some((file, holds)) = texture else {
            return fallback.clone();
        };
        let view = asset_manager.textures.load(&file, holds);
        let view = view.unwrap_or_else(|e| {
            errors.push(format!("Failed to load texture '{file}' of '{base}': {e}"));
            match holds {
                Holds::Color => missing(),
                Holds::Normal | Holds::Data => fallback.clone(),
            }
        });
        files.push(file);
        view
    };
    let [albedo, normal, metallic_roughness, ao] = def.textures(&base);
    let material = Material {
        albedo: load(albedo, &fallback.albedo),
        normal: load(normal, &fallback.normal),
        metallic_roughness: load(metallic_roughness, &fallback.metallic_roughness),
        ao: load(ao, &fallback.ao),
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

        // The streamer looks after its cells, but not after a material.
        let coord = glam::IVec2::ZERO;
        let cell = renderer("cell.mesh", &["cell.material"]);
        world.spawn((cell, StreamedCell { coord }));
        let missing = unresolved_paths(&world, &meshes, |_| false, &none);
        assert!(!missing.contains("cell.mesh") && missing.contains("cell.material"));

        // Loaded, but its materials are still to be read from its file.
        for unset in [&[][..], &[""]] {
            let entity = world.spawn((renderer("hero.mesh", unset),));
            let missing = unresolved_paths(&world, &meshes, |_| false, &none);
            assert!(missing.contains("hero.mesh"));
            world.despawn(entity).expect("it is there");
        }
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    /// The model is used and not written into the entity, which a save would keep.
    #[cfg(feature = "editor")]
    #[test]
    fn an_entity_keeps_its_two_materials_when_the_model_has_three() {
        let name = format!("crusty_own_materials_{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&root).expect("a directory");
        let write = |slots: &[&str]| {
            let slot = |name: &&str| format!(r#"(name: "{name}", material_path: "{name}")"#);
            let slots: Vec<String> = slots.iter().map(slot).collect();
            let text = format!("(version: 1, materials: [{}])", slots.join(", "));
            std::fs::write(root.join("hero.mesh.import"), text).expect("written");
        };
        let renderer = |materials: &[&str]| MeshRenderer {
            mesh_path: "hero.mesh".to_string(),
            material_paths: materials.iter().map(|m| m.to_string()).collect(),
            ..Default::default()
        };
        let mut world = World::new();
        let two = world.spawn((renderer(&["mine", "yours"]),));
        let none = world.spawn((renderer(&[]),));
        let files = AssetFiles::in_folder(&root);
        let mut errors = Vec::new();
        for slots in [&["a", "b"][..], &["a", "b", "c"]] {
            write(slots);
            import_file_changed(&mut world, "hero.mesh.import");
            read_own_materials(&mut world, &files, &mut errors);
            assert!(errors.is_empty(), "{errors:?}");
            let get = |entity| world.get::<&MeshRenderer>(entity).expect("drawn");
            assert_eq!(get(two).materials(), ["mine", "yours"]);
            assert_eq!(get(two).own_materials().map(<[_]>::len), Some(slots.len()));
            assert_eq!(get(none).materials(), slots);
            assert!(get(none).material_paths.is_empty());
        }

        // Those of the mesh it had before do not stay.
        let mut renderer = world.get::<&mut MeshRenderer>(none).expect("drawn");
        renderer.mesh_path = "other.mesh".to_string();
        assert!(renderer.materials().is_empty() && needs_own(&renderer));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    /// The Mesh editor and an import write it, and an open scene hears of it from
    /// the watcher alone.
    #[cfg(feature = "editor")]
    #[test]
    fn a_written_import_file_is_reported() {
        use rust_engine::assets::{HotReloadWatcher, ReloadEvent};
        use rust_engine::engine::utils::atomic_file::atomic_write;
        let root = std::env::temp_dir().join(format!("crusty_import_file_{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("a directory");
        let (sender, events) = std::sync::mpsc::channel();
        let mut watcher = HotReloadWatcher::new(sender);
        watcher.watch(std::slice::from_ref(&root)).expect("watched");
        atomic_write(&root.join("hero.glb.import"), "()").expect("written");
        let path = loop {
            match events.recv_timeout(std::time::Duration::from_secs(20)) {
                Ok(ReloadEvent::FileChanged { .. }) => {}
                Ok(ReloadEvent::ImportFileChanged { path }) => break path,
                event => panic!("{event:?}"),
            }
        };
        assert!(path.ends_with("/hero.glb.import"), "{path}");
        drop(watcher);
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_missing_texture_is_magenta_and_is_waited_for() {
        let renderer = match rust_engine::Renderer::new_headless([64, 48], false) {
            Ok(renderer) => renderer,
            Err(e) => {
                return rust_engine::engine::rendering::common::gpu_context::skip_device_test(e)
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
        let missing = view();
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
                path,
                &asset_manager,
                &fallback,
                &mut || missing.clone(),
                &mut files,
                &mut errors,
            );
            (material, files, errors)
        };

        let (brick, files, errors) = load("walls\\brick.material");
        let brick = brick.expect("a material");
        assert!(errors.len() == 1 && errors[0].contains("gone.png"));
        assert_eq!(files, ["walls/brick.material", "walls/gone.png"]);
        assert!(Arc::ptr_eq(&brick.albedo, &missing));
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
