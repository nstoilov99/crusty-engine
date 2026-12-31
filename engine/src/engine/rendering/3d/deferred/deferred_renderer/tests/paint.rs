//! Painted ground shows the weights of its place, from the pages that it has.

use super::local_lights::on_floor;
use super::{some_entities, Stage, Thing, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::rendering::common::readback::read_back;
use crate::engine::rendering::rendering_3d::material::Material;
use crate::engine::rendering::rendering_3d::{GpuMesh, PaintArena, Vertex3D, NEAR_PAGES};
use crate::engine::utils::run_seed::splitmix64;
use game_shared::paint::{Far, Texel, Weights, SECTOR_METRES};
use glam::{IVec2, Mat4, Vec2, Vec3, Vec4};

const METRES: f32 = SECTOR_METRES as f32;
/// The colors of the four materials. The last one is none of the others.
const COLORS: [Vec3; 4] = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ZERO];

/// Broad stripes, with something else at each place on top.
fn texel_at(at: IVec2) -> Texel {
    let other = splitmix64(at.x as u64 ^ (at.y as u64) << 32);
    let stripes = (at.as_vec2() / 40.0).to_array().map(f32::sin);
    let part = |wave: f32, shift: u32| ((wave + 1.0) * 40.0) as u8 + (other >> shift) as u8 % 40;
    let [a, b] = [part(stripes[0], 0), part(stripes[1], 8)];
    [255 - a - b, a, b, 0]
}

fn weights(sector: IVec2) -> Weights {
    Weights::new(|x, y| texel_at(sector * SECTOR_METRES + IVec2::new(x, y)))
}

/// All levels of a sector's weights.
fn levels(weights: &Weights) -> Vec<Vec<Texel>> {
    let finest = weights.texels().to_vec();
    std::iter::once(finest).chain(weights.coarser()).collect()
}

/// The weights at a place in a sector, as the shader should have them.
fn expected(levels: &[Vec<Texel>], place: Vec2, level: f32) -> Vec4 {
    let of = |level: usize| {
        let side = (SECTOR_METRES >> level) as usize + 1;
        let at = place / (1 << level) as f32;
        let from = at.floor().min(Vec2::splat(side as f32 - 2.0));
        let part = at - from;
        let [x, y] = [from.x as usize, from.y as usize];
        let texel = |x: usize, y: usize| {
            Vec4::from(levels[level][y * side + x].map(|it| it as f32)) / 255.0
        };
        let row = |y| texel(x, y).lerp(texel(x + 1, y), part.x);
        row(y).lerp(row(y + 1), part.y)
    };
    let level = level.clamp(0.0, 8.0);
    let fine = level as usize;
    of(fine).lerp(of((fine + 1).min(8)), level.fract())
}

/// Ground at height 0 with its corner at the origin, and that corner's cell.
fn ground(stage: &Stage) -> GpuMesh {
    let corner = |x: f32, y: f32| Vertex3D {
        position: [x * 64.0, y * 64.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        uv: [x, y],
        tangent: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    };
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let corners = corners.map(|(x, y)| corner(x, y));
    stage.mesh(&corners, &[0, 1, 2, 0, 2, 3])
}

/// The four cells of each side of two sectors, one beside the other.
const CELLS: usize = 32;

struct Painted {
    stage: Stage,
    arena: PaintArena,
    materials: [u32; 4],
    mesh: GpuMesh,
}

impl Painted {
    fn new() -> Option<Self> {
        let mut stage = Stage::new()?;
        for (name, color) in ["r", "g", "b", "none"].into_iter().zip(COLORS) {
            let material = Material {
                base_color_factor: color.extend(1.0).into(),
                ..stage.materials.fallback().clone()
            };
            stage.materials.insert(name, Some(material), Vec::new());
        }
        stage.materials.update().expect("a table");
        let index = |name| stage.materials.index(name).expect("in the table");
        let materials = ["r", "g", "b", "none"].map(index);
        let arena = PaintArena::new(stage.gpu.geometry.clone(), 2).expect("an arena");
        let mesh = ground(&stage);
        Some(Self {
            stage,
            arena,
            materials,
            mesh,
        })
    }

    fn paint(&mut self, sector: IVec2, weights: &Weights, is_near: bool) {
        let stager = self.arena.stager();
        let far = stager.far(&Far::of(weights)).expect("staged");
        let far = self.arena.place(far).expect("a page");
        let near = is_near.then(|| {
            let near = stager.near(weights).expect("staged");
            self.arena.place(near).expect("a page")
        });
        self.arena.set_far(sector, far);
        self.arena.set_near(sector, near);
    }

    /// The next pictures are of what is painted now.
    fn update(&mut self) {
        self.stage.paint = Some(self.arena.frame(self.materials, [8.0, 3.0, 64.0, 1.0]));
    }

    /// The color of each pixel.
    fn draw(&mut self, camera: &Camera3D) -> Vec<Vec3> {
        let entities = some_entities::<CELLS>();
        let paint = self.stage.paint.as_ref().expect("a frame's paint");
        let mut things = Vec::new();
        self.stage.painted.clear();
        for (i, entity) in (0..).zip(entities) {
            let sector = IVec2::new(i / 16, 0);
            let cell = IVec2::new(i % 4, i / 4 % 4);
            self.stage.painted.push((entity, paint.of(sector, cell)));
            let at = (sector * SECTOR_METRES + cell * 64).as_vec2();
            things.push(Thing {
                entity,
                mesh: &self.mesh,
                model: Mat4::from_translation(at.extend(0.0)),
                palette: &[],
            });
        }
        self.stage.draw(&camera.view(), &things);
        let albedo = self.stage.renderer.gbuffer.albedo.image();
        let albedo = read_back(&self.stage.gpu, albedo).expect("read");
        let albedo: Vec<[u8; 4]> = bytemuck::pod_collect_to_vec(&albedo);
        let color = |[r, g, b, _]: [u8; 4]| Vec3::from([r, g, b].map(f32::from)) / 255.0;
        albedo.into_iter().map(color).collect()
    }

    /// How far the picture is off at most, and how many pixels were looked at. `coarsest_near`
    /// is the finest level of each sector.
    fn off(&mut self, camera: &Camera3D, of: &[Vec<Vec<Texel>>; 2], finest: [f32; 2]) -> f32 {
        let seen = self.draw(camera);
        let place = |pixel| camera.position + on_floor(camera, 0.0, pixel);
        let (mut worst, mut count) = (0.0f32, 0);
        for (pixel, seen) in seen.into_iter().enumerate() {
            let [x, y] = [pixel % SIZE[0] as usize, pixel / SIZE[0] as usize];
            let at = place(pixel).truncate();
            let is_inside = at.min_element() > 0.0 && at.x < 2.0 * METRES && at.y < METRES;
            let sector = usize::from(at.x >= METRES);
            // The two pixels beside it in its block of four, which the GPU compares.
            let beside = [pixel ^ 1, (y ^ 1) * SIZE[0] as usize + x];
            let beside = beside.map(|it| place(it).truncate());
            let is_same = |it: Vec2| usize::from(it.x >= METRES) == sector;
            if !is_inside || !beside.into_iter().all(is_same) {
                continue;
            }
            let [along_x, along_y] = beside.map(|it| it.distance(at));
            let away = on_floor(camera, 0.0, pixel).length();
            let level = (away / 240.0 - 1.0).clamp(0.0, 1.0) * 2.0;
            let level = level.max(0.5 * (along_x * along_y).log2());
            let level = level.max(finest[sector]);
            let place = at - Vec2::new(sector as f32 * METRES, 0.0);
            let weights = expected(&of[sector], place, level).to_array();
            let sum = COLORS.into_iter().zip(weights);
            let sum: Vec3 = sum.map(|(color, weight)| color * weight).sum();
            worst = worst.max((seen - sum).abs().max_element());
            count += 1;
        }
        assert!(count > 5_000, "{count} pixels");
        worst
    }
}

fn camera(at: Vec3, down: f32) -> Camera3D {
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.position = at;
    camera.direction = Vec3::new(0.0, down.cos(), -down.sin());
    camera
}

#[test]
fn the_ground_shows_the_weights_of_its_place_from_near_and_far() {
    let Some(mut it) = Painted::new() else {
        return;
    };
    let both = [IVec2::ZERO, IVec2::X].map(weights);
    let of = [0, 1].map(|i| levels(&both[i]));
    let nothing = [0, 1].map(|_| levels(&Weights::default()));
    let views = [
        // Over the edge between the two, and over an edge of two cells.
        camera(Vec3::new(255.0, 60.0, 12.0), 1.2),
        camera(Vec3::new(130.0, 128.0, 30.0), 1.5),
        // Where one level goes over into the next, and flat over the ground.
        camera(Vec3::new(256.0, 20.0, 330.0), 1.2),
        camera(Vec3::new(200.0, 1.0, 3.0), 0.2),
        camera(Vec3::new(256.0, 100.0, 900.0), 1.5),
    ];
    // On an 8-bit target, of weights with 8 bits.
    const NOTHING: f32 = 2.5 / 255.0;

    it.update();
    for camera in &views {
        let off = it.off(camera, &nothing, [2.0; 2]);
        assert!(off < NOTHING, "unpainted: {off}");
    }
    it.paint(IVec2::ZERO, &both[0], true);
    it.paint(IVec2::X, &both[1], false);
    it.update();
    for (i, camera) in views.iter().enumerate() {
        let off = it.off(camera, &of, [0.0, 2.0]);
        assert!(off < NOTHING, "view {i}, one without its finest: {off}");
    }
    it.paint(IVec2::X, &both[1], true);
    it.update();
    for (i, camera) in views.iter().enumerate() {
        let off = it.off(camera, &of, [0.0; 2]);
        assert!(off < NOTHING, "view {i}: {off}");
    }
    it.arena.remove(IVec2::ZERO);
    it.update();
    let [_, right] = of;
    let of = [levels(&Weights::default()), right];
    let off = it.off(&views[0], &of, [2.0, 0.0]);
    assert!(off < NOTHING, "one that is not painted any more: {off}");
}

/// A frame that is on its way still shows what was there when it was made, and a page that no
/// frame has is given away again.
#[test]
fn new_weights_do_not_change_a_frame_that_is_on_its_way() {
    let Some(mut it) = Painted::new() else {
        return;
    };
    let old = weights(IVec2::ZERO);
    let new = weights(IVec2::Y);
    let camera = camera(Vec3::new(100.0, 100.0, 20.0), 1.3);
    it.paint(IVec2::ZERO, &old, true);
    it.update();
    let first = it.draw(&camera);
    it.paint(IVec2::ZERO, &new, true);
    assert!(it.draw(&camera) == first, "the frame of before");
    it.update();
    let second = it.draw(&camera);
    assert!(second != first);

    // All pages, over and over: none is lost, and none is given to two.
    let far = Far::of(&new);
    for round in 0..3 {
        let mut pages = Vec::new();
        for i in 0..NEAR_PAGES * 2 {
            let staged = it.arena.stager().near(&old).expect("staged");
            let page = it.arena.place(staged);
            assert!(
                page.is_some() || i >= NEAR_PAGES,
                "page {i} in round {round}"
            );
            pages.extend(page);
        }
        assert!(it.draw(&camera) == second, "round {round}");
        // The copies that are done let go of them when the next frame begins.
        drop(pages);
        it.draw(&camera);
    }
    let mut far_pages = Vec::new();
    while let Some(page) = it.arena.place(it.arena.stager().far(&far).expect("staged")) {
        far_pages.push(page);
    }
    assert!(it.draw(&camera) == second);
}
