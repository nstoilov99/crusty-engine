pub mod capture;
pub mod common;
pub mod counters;
pub mod error;
pub mod frame_packet;
pub mod gpu_timer;
pub mod graph;
pub mod pipeline_registry;
pub mod quality;
pub mod render_target;
pub mod render_thread;
#[cfg(feature = "editor")]
pub mod shader_compiler;

#[path = "3d"]
pub mod rendering_3d {
    mod atmosphere;
    pub mod deferred;
    mod geometry_pool;
    mod geometry_store;
    pub mod gpu_cull;
    mod ground_paint;
    mod local_lights;
    pub mod material;
    pub mod material_instance;
    pub mod mesh;
    pub mod mesh_manager;
    mod props;
    pub mod shadow;
    mod shadow_mesh;
    pub mod skinning;
    pub mod vertex;

    pub use atmosphere::{Atmosphere, SkyLight, REST_TABLE, SUN_TABLE};
    pub use deferred::sky_pass::DrawnSky;
    pub use deferred::*;
    pub use geometry_pool::{BlockSize, BlockSource, GeometryPool, PoolRange};
    pub use geometry_store::{Detail, GeometryStore, MeshGeometry};
    pub use gpu_cull::{
        CullCheck, DrawInstance, DrawList, DrawnInstance, DrawnMesh, FrameDraws, Owner,
    };
    pub use ground_paint::{
        FramePaint, PaintArena, PaintPage, PaintStager, StagedPaint, NEAR_PAGES, NO_PAINT,
        SPARE_FAR_PAGES,
    };
    pub use local_lights::{LocalLight, MAX_LOCAL_LIGHTS};
    pub use material::{Material, MaterialStore, MaterialTable};
    pub use material_instance::MaterialInstanceDef;
    pub use mesh::{create_cube, create_plane};
    pub use mesh_manager::{GpuMesh, MeshManager, StagedGpuMesh};
    pub use props::{FrameProps, PropArena, PropStager, StagedProps};
    pub use shadow::*;
    pub use skinning::{
        FrameRegions, InstanceData, PaletteRingSync, SkinnedPaletteFrame, SkinningBackend, NO_LAST,
        PALETTE_RING_REGIONS, PALETTE_RING_SLOTS,
    };
    pub use vertex::Vertex3D;
}

pub use common::*;
pub use counters::*;
pub use error::RenderError;
pub use render_target::RenderTarget;
