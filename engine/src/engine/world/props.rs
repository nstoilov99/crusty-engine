//! The props of a world on the GPU. The large ones are there as long as the world is, the
//! small ones of a sector while the camera is near it. The ground does not wait for them, for
//! those that come in are far away and tiny.
//!
//! A list that fails is tried again after the camera was away.

use super::ground::in_parallel;
use super::lifecycle::StreamingCtx;
use super::streamer::{LoadedWorld, WorldStreamer};
use crate::engine::assets::asset_source::{self, AssetFiles};
use crate::engine::assets::model_loader::read_model;
use crate::engine::rendering::rendering_3d::{
    FrameProps, GeometryStore, MaterialStore, MeshManager, PropArena, PropStager, StagedGpuMesh,
    StagedProps,
};
use game_shared::props::{self, PropKind, PropList};
use glam::{IVec2, Vec2};
use std::collections::HashMap;
use std::error::Error;

/// The page of the large ones. Those of the sectors follow in the order of the manifest.
const LARGE: usize = 0;

enum State {
    Absent,
    /// With the number of its job.
    Asked(u64),
    /// The arena has it, and shows it while the camera is near.
    Loaded,
    Failed,
}

struct Page {
    id: usize,
    list: PropList,
    state: State,
}

pub(super) struct Props {
    arena: PropArena,
    /// By their sector.
    pages: HashMap<IVec2, Page>,
    /// The meshes that it holds.
    meshes: Vec<String>,
}

/// What a worker needs for the list of a sector.
pub(super) struct PropJob {
    stager: PropStager,
    id: usize,
    list: PropList,
}

impl PropJob {
    pub(super) fn run(self) -> Result<StagedProps, String> {
        let props = read(&self.list)?;
        let staged = self.stager.stage(self.id, props);
        staged.map_err(|e| format!("{}: {e}", self.list.path))
    }
}

pub(super) fn read(list: &PropList) -> Result<Vec<props::Prop>, String> {
    let bytes = asset_source::read_bytes(&list.path).map_err(|e| e.to_string());
    let props = bytes.and_then(|bytes| props::read(&bytes, &list.counts));
    props.map_err(|e| format!("{}: {e}", list.path))
}

/// Each sector that has a list, and its page.
fn pages(world: &LoadedWorld) -> impl Iterator<Item = (IVec2, usize, &PropList)> {
    let sectors = world.manifest.sectors.iter();
    let lists = sectors.filter_map(|it| Some((it.coord.into(), it.props.as_ref()?)));
    let numbered = lists.zip(LARGE + 1..);
    numbered.map(|((at, list), id)| (at, id, list))
}

impl Props {
    /// Loads the meshes, and shows the large ones.
    fn new(world: &LoadedWorld, offset: Vec2, ctx: &mut StreamingCtx) -> Result<Self, String> {
        let mut meshes = Vec::new();
        let arena = arena(world, offset, ctx.meshes, ctx.geometry, &mut meshes);
        let arena = arena.inspect_err(|_| release(&meshes, ctx.meshes))?;
        let pages = pages(world).map(|(at, id, list)| {
            let (list, state) = (list.clone(), State::Absent);
            (at, Page { id, list, state })
        });
        Ok(Self {
            arena,
            pages: pages.collect(),
            meshes,
        })
    }

    /// Shows what is there of the sectors that are near, and forgets what was asked for the
    /// others.
    pub(super) fn look_around(&mut self, is_near: impl Fn(IVec2) -> bool) {
        for (at, page) in &mut self.pages {
            let is_shown = self.arena.is_shown(page.id);
            let changed = match (is_near(*at), &page.state) {
                (true, State::Loaded) if !is_shown => self.arena.show(page.id),
                (false, State::Loaded) if is_shown => self.arena.hide(page.id),
                (false, State::Asked(_) | State::Failed) => {
                    page.state = State::Absent;
                    Ok(())
                }
                _ => Ok(()),
            };
            debug_assert!(changed.is_ok(), "it is loaded, and not yet as it is to be");
        }
    }

    pub(super) fn is_absent(&self, at: IVec2) -> bool {
        let page = self.pages.get(&at);
        matches!(page, Some(page) if matches!(page.state, State::Absent))
    }

    pub(super) fn is_asked(&self, at: IVec2, id: u64) -> bool {
        let page = self.pages.get(&at);
        matches!(page, Some(page) if matches!(page.state, State::Asked(asked) if asked == id))
    }

    /// Whether they are still to come, if the sector is near.
    pub(super) fn is_waiting(&self, at: IVec2) -> bool {
        let page = self.pages.get(&at);
        page.is_some_and(|it| matches!(it.state, State::Absent | State::Asked(_)))
    }

    pub(super) fn job(&self, at: IVec2) -> Option<PropJob> {
        let page = self.pages.get(&at)?;
        Some(PropJob {
            stager: self.arena.stager(),
            id: page.id,
            list: page.list.clone(),
        })
    }

    pub(super) fn asked(&mut self, at: IVec2, id: u64) {
        self.set(at, State::Asked(id));
    }

    /// Shows them, since they are asked for only near the camera.
    pub(super) fn came(
        &mut self,
        at: IVec2,
        staged: Result<StagedProps, String>,
    ) -> Result<(), String> {
        let added = staged.and_then(|it| self.arena.add(it).map_err(|e| e.to_string()));
        self.set(at, added.as_ref().map_or(State::Failed, |_| State::Loaded));
        added
    }

    fn set(&mut self, at: IVec2, state: State) {
        if let Some(page) = self.pages.get_mut(&at) {
            page.state = state;
        }
    }
}

fn arena(
    world: &LoadedWorld,
    offset: Vec2,
    meshes: &mut MeshManager,
    geometry: &std::sync::Arc<GeometryStore>,
    held: &mut Vec<String>,
) -> Result<PropArena, String> {
    let kinds = &world.manifest.prop_kinds;
    let staged = in_parallel(kinds, |PropKind { mesh, .. }| {
        let model = read_model(&AssetFiles::game(), mesh).map_err(|e| e.to_string())?;
        let staged = StagedGpuMesh::of_model(&model, geometry);
        staged.map_err(|e| format!("{mesh}: {e}"))
    });
    for (PropKind { mesh, .. }, staged) in kinds.iter().zip(staged) {
        let staged = staged?;
        if staged.len() != 1 {
            let parts = staged.len();
            return Err(format!("{mesh} has {parts} parts, and a prop has one"));
        }
        let placed = meshes.acquire_streamed(mesh, staged, geometry);
        placed.map_err(|e| format!("{mesh}: {e}"))?;
        held.push(mesh.clone());
    }
    let mesh = |kind: &PropKind| {
        let index = meshes.first_index_for_path(&kind.mesh)?;
        Some((index, meshes.get(index)?))
    };
    let of_kinds: Option<Vec<_>> = kinds.iter().map(mesh).collect();
    let of_kinds = of_kinds.ok_or("a mesh is gone")?;

    let none = vec![0; kinds.len()];
    let large = world.manifest.large_props.as_ref();
    let large = large.map_or(&none, |list| &list.counts);
    let small = pages(world).map(|(_, _, list)| &list.counts);
    let lists = std::iter::once(large).chain(small).map(Vec::as_slice);
    let make = || -> Result<PropArena, Box<dyn Error>> {
        let offset = offset.extend(0.0);
        let mut arena = PropArena::new(geometry.clone(), &of_kinds, lists, offset)?;
        if let Some(large) = &world.large_props {
            let staged = arena.stager().stage(LARGE, large.clone())?;
            arena.add(staged)?;
        }
        Ok(arena)
    };
    make().map_err(|e| e.to_string())
}

fn release(held: &[String], meshes: &mut MeshManager) {
    for mesh in held {
        meshes.release_streamed(mesh);
    }
}

impl WorldStreamer {
    /// In the first frame of a world.
    pub(super) fn show_props(&mut self, ctx: &mut StreamingCtx<'_>) {
        crate::profile_function!();
        let world = self.world.as_ref().expect("active");
        if self.no_props || world.manifest.prop_kinds.is_empty() {
            return;
        }
        match Props::new(world, self.offset, ctx) {
            Ok(props) => self.runtime.props = Some(props),
            Err(e) => self.runtime.warn(format!("no props: {e}")),
        }
    }

    pub(super) fn remove_props(&mut self, ctx: &mut StreamingCtx<'_>) {
        if let Some(props) = self.runtime.props.take() {
            release(&props.meshes, ctx.meshes);
        }
    }

    /// How many are drawn, seen or not.
    pub fn shown_props(&self) -> u32 {
        let props = self.runtime.props.as_ref();
        props.map_or(0, |it| it.arena.count())
    }

    /// Of all kinds of props, near the camera or not.
    pub fn prop_materials(&self) -> impl Iterator<Item = &str> {
        let world = self.world.iter().filter(|_| !self.no_props);
        let kinds = world.flat_map(|it| &it.manifest.prop_kinds);
        kinds.map(|kind| kind.material.as_str())
    }

    /// Those that a frame draws, all in `forced_level` if there is one. `materials` have been told of
    /// [`Self::prop_materials`].
    pub fn frame_props(
        &self,
        forced_level: Option<usize>,
        materials: &MaterialStore,
    ) -> Result<Option<FrameProps>, Box<dyn Error>> {
        let Some(props) = &self.runtime.props else {
            return Ok(None);
        };
        // What is wrong with one that is not there was said when it was loaded.
        let indices = self.prop_materials();
        let indices = indices.map(|path| materials.index(path).unwrap_or(0));
        Ok(Some(props.arena.frame(forced_level, indices.collect())?))
    }

    /// The sectors of which a frame lacks props that the world has, or textures of them: its
    /// own or the large ones. `materials` is what [`Self::frame_props`] got.
    pub fn without_props(
        &self,
        drawn: Option<&FrameProps>,
        materials: &MaterialStore,
    ) -> Vec<IVec2> {
        let Some(world) = &self.world else {
            return Vec::new();
        };
        let is_drawn = |id| drawn.is_some_and(|it| it.is_whole(id, materials));
        let lacks_large = world.manifest.large_props.is_some() && !is_drawn(LARGE);
        let sectors = world.manifest.sectors.iter().map(|it| it.coord.into());
        let mut lacks: Vec<IVec2> = sectors.filter(|_| lacks_large).collect();
        let of_sectors = pages(world).filter(|(_, id, _)| !is_drawn(*id));
        lacks.extend(of_sectors.map(|(at, _, _)| at));
        lacks
    }
}
