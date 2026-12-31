//! The sun's shadow at points of the world, through the function that the
//! lighting shader calls.

use super::{some_entities, DebugView, Stage, Thing, SIZE};
use crate::engine::camera::{Camera3D, CameraView};
use crate::engine::ecs::components::{DirectionalLight, Sky};
use crate::engine::rendering::rendering_3d::shadow::{
    cascades_around, Cascade, CASCADES, CASTER_REACH, SHADOW_MAP_SIZE,
};
use crate::engine::rendering::rendering_3d::shadow_mesh::tests::skinned_ball;
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky, GpuMesh, Vertex3D};
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage};
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, PrimaryCommandBufferAbstract,
};
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, Pipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};
use vulkano::sync::GpuFuture;

mod probe_cs {
    vulkano_shaders::shader! {
        ty: "compute",
        path: "src/engine/rendering/shaders/deferred/shadow_probe.comp",
    }
}

/// A place on a surface.
#[derive(Clone, Copy, Debug)]
struct Point {
    position: Vec3,
    normal: Vec3,
}

/// What the shader says of a point.
#[derive(Clone, Copy, Debug)]
struct Shade {
    /// How much of the sun it gets.
    sun: f32,
    /// How much of its shadow each cascade gives.
    cascades: [f32; CASCADES],
}

impl Shade {
    /// Which cascade the shadow is from. 1.25 is three parts of cascade 1 and one of
    /// cascade 2; [`CASCADES`] is none.
    fn cascade(&self) -> f32 {
        let given: f32 = self.cascades.iter().sum();
        let of_each = (0..).zip(self.cascades).map(|(i, share)| i as f32 * share);
        of_each.sum::<f32>() + (1.0 - given) * CASCADES as f32
    }
}

struct Probe {
    pipeline: Arc<ComputePipeline>,
}

impl Probe {
    fn new(stage: &Stage) -> Self {
        let device = stage.gpu.device.clone();
        let shader = probe_cs::load(device.clone()).expect("a shader");
        let entry = shader.entry_point("main").expect("main");
        let shader = PipelineShaderStageCreateInfo::new(entry);
        let layout = PipelineDescriptorSetLayoutCreateInfo::from_stages([&shader])
            .into_pipeline_layout_create_info(device.clone())
            .expect("a layout");
        let layout = PipelineLayout::new(device.clone(), layout).expect("a layout");
        let info = ComputePipelineCreateInfo::stage_layout(shader, layout);
        let pipeline = ComputePipeline::new(device, None, info).expect("a pipeline");
        Self { pipeline }
    }

    /// What the shader says of each point in the frame that `stage` drew last.
    fn shades(&self, stage: &Stage, points: &[Point]) -> Vec<Shade> {
        let gpu = &stage.gpu;
        let points = points.iter().map(|point| probe_cs::Point {
            position: point.position.extend(1.0).into(),
            normal: point.normal.extend(0.0).into(),
        });
        let points = buffer(stage, points);
        let nothing = probe_cs::Shade {
            cascades: [-1.0; 4],
            sun: [-1.0; 4],
        };
        let shades = buffer(stage, (0..points.len() as usize).map(|_| nothing));
        let shadow_pass = &stage.renderer.shadow_pass;
        let layouts = self.pipeline.layout().set_layouts();
        let set = |index: usize, writes: Vec<WriteDescriptorSet>| {
            let allocator = gpu.descriptor_set_allocator.clone();
            DescriptorSet::new(allocator, layouts[index].clone(), writes, []).expect("a set")
        };
        let (map, sampler) = (shadow_pass.shadow_map(), shadow_pass.shadow_sampler());
        let uniforms = stage.renderer.frame_set.buffer(stage.slot).clone();
        let sets = [
            set(
                0,
                vec![
                    WriteDescriptorSet::buffer(0, points.clone()),
                    WriteDescriptorSet::buffer(1, shades.clone()),
                ],
            ),
            set(
                1,
                vec![WriteDescriptorSet::image_view_sampler(0, map, sampler)],
            ),
            set(2, vec![WriteDescriptorSet::buffer(0, uniforms)]),
        ];
        let to_sun = -Vec3::from(stage.light.directional_light_dir).normalize();
        let sun = probe_cs::Sun {
            to_sun: to_sun.into(),
            shadow_normal_offset: stage.light.shadow_normal_offset,
        };
        let mut builder = AutoCommandBufferBuilder::primary(
            gpu.command_buffer_allocator.clone(),
            gpu.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a builder");
        let layout = self.pipeline.layout().clone();
        builder
            .bind_pipeline_compute(self.pipeline.clone())
            .expect("bound")
            .bind_descriptor_sets(PipelineBindPoint::Compute, layout.clone(), 0, sets.to_vec())
            .expect("bound")
            .push_constants(layout, 0, sun)
            .expect("pushed");
        // SAFETY: the shader stops at the end of the points, and there are as many shades.
        unsafe { builder.dispatch([points.len().div_ceil(64) as u32, 1, 1]) }.expect("dispatched");
        builder
            .build()
            .expect("recorded")
            .execute(gpu.queue.clone())
            .expect("submitted")
            .then_signal_fence_and_flush()
            .expect("flushed")
            .wait(None)
            .expect("done");
        let shades = shades.read().expect("read");
        let shade = |shade: &probe_cs::Shade| Shade {
            sun: shade.sun[0],
            cascades: shade.cascades,
        };
        let shades: Vec<_> = shades.iter().map(shade).collect();
        assert!(shades.iter().all(|shade| shade.sun >= 0.0), "all of them");
        shades
    }
}

fn buffer<T: BufferContents>(
    stage: &Stage,
    items: impl ExactSizeIterator<Item = T>,
) -> vulkano::buffer::Subbuffer<[T]> {
    Buffer::from_iter(
        stage.gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::STORAGE_BUFFER,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
        items,
    )
    .expect("a buffer")
}

const LIGHT: Vec3 = Vec3::new(0.48, 0.36, -0.8);

/// A stage whose sun casts shadows, and a cube of 1 m.
fn sunny() -> Option<(Stage, Probe, GpuMesh)> {
    let mut stage = Stage::new()?;
    stage.light.directional_light_dir = LIGHT.into();
    stage.light.shadow_normal_offset = DirectionalLight::default().shadow_normal_offset;
    stage.light.shadow_enabled = 1.0;
    let probe = Probe::new(&stage);
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    Some((stage, probe, cube))
}

fn thing(entity: hecs::Entity, mesh: &GpuMesh, model: Mat4) -> Thing<'_> {
    Thing {
        entity,
        mesh,
        model,
        palette: &[],
    }
}

/// Half as wide as the cascades are.
fn halves(stage: &Stage) -> [f32; CASCADES] {
    stage.shadows.cascade_sizes.map(|size| size / 2.0)
}

fn texels(stage: &Stage) -> [f32; CASCADES] {
    let sizes = stage.shadows.cascade_sizes;
    sizes.map(|size| size / SHADOW_MAP_SIZE as f32)
}

/// Looks along the ground from 1.7 m above `at`.
fn walker(at: Vec3) -> CameraView {
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.position = at + Vec3::Z * 1.7;
    camera.direction = Vec3::X;
    camera.view()
}

/// The gate of M15: what one step of the camera may change. In a band where one
/// cascade fades into the next, 0.01 for each texel that the inner box moves.
#[test]
fn a_moving_camera_does_not_move_the_shadows() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let entities: [_; 98] = some_entities();

    for origin in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
        // A floor, and on it the same turned boxes for each cascade, as large as it is.
        let floor = Mat4::from_translation(origin - Vec3::Z * 0.5)
            * Mat4::from_scale(Vec3::new(2500.0, 2500.0, 1.0));
        let mut things = vec![thing(entities[97], &cube, floor)];
        for scale in [1.0, 3.0, 9.0, 27.0] {
            for i in 0..25 {
                // Where the boxes of the cascade before are.
                if i == 12 && scale > 1.0 {
                    continue;
                }
                let place = Vec3::new((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0, 0.0) * 9.0;
                let height = 1.0 + (i * 7 % 5) as f32;
                let model = Mat4::from_translation(origin)
                    * Mat4::from_scale(Vec3::splat(scale))
                    * Mat4::from_translation(place + Vec3::Z * height / 2.0)
                    * Mat4::from_rotation_z(i as f32 * 0.37)
                    * Mat4::from_scale(Vec3::new(1.5, 1.0, height));
                things.push(thing(entities[things.len() - 1], &cube, model));
            }
        }
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        let mut look = |stage: &mut Stage, from: Vec3, to: Vec3| {
            camera.look_at(origin + from, origin + to);
            stage.draw(&camera.view(), &things);
        };
        let start = Vec3::new(-8.0, 1.0, 1.7);
        look(&mut stage, start, Vec3::ZERO);

        // Points on the floor that a shadow's edge crosses, but for a few: in every
        // cascade, and where it fades into the next.
        let mut points = Vec::new();
        for (cascade, scale) in [1.0, 3.0, 9.0, 27.0].into_iter().enumerate() {
            let grid = (0..160_000).map(|i| Point {
                position: origin
                    + Vec3::new((i % 400) as f32 - 199.5, (i / 400) as f32 - 199.5, 0.0)
                        * 0.14
                        * scale,
                normal: Vec3::Z,
            });
            let grid: Vec<_> = grid.collect();
            let shades = probe.shades(&stage, &grid);
            let mut take = |edge: bool, fades: bool, count: usize| {
                let fits = |shade: &Shade| {
                    let within = shade.cascade() - cascade as f32;
                    let there = match fades {
                        true => 0.0 < within && within < 1.0,
                        false => within == 0.0,
                    };
                    there && edge == (0.02..0.98).contains(&shade.sun)
                };
                let found = grid.iter().zip(&shades).filter(|(_, shade)| fits(shade));
                let found: Vec<Point> = found.map(|(point, _)| *point).collect();
                assert!(found.len() >= count, "cascade {cascade}: {}", found.len());
                points.extend(found.iter().step_by(found.len() / count).take(count));
            };
            take(true, false, 110);
            take(true, true, 110);
            take(false, false, 30);
        }
        assert_eq!(points.len(), 1000);

        let mut moves = Vec::new();
        for step in 0..=100 {
            let walked = start + Vec3::new(0.037, 0.021, 0.004) * step as f32;
            moves.push(("walk", walked, Vec3::ZERO));
        }
        for step in 0..100 {
            let angle = step as f32 * 0.063;
            let around = Vec3::new(angle.cos() * 9.0, angle.sin() * 9.0, 4.0);
            moves.push(("orbit", around, Vec3::ZERO));
        }
        for step in 0..50 {
            let angle = step as f32 * 0.126;
            let ahead = Vec3::new(angle.cos(), angle.sin(), -0.2);
            moves.push(("turn", start, start + ahead));
        }
        let mut last: Option<(&str, Vec3, Vec<Shade>)> = None;
        let mut found = std::collections::BTreeMap::<&str, (usize, usize, f32)>::new();
        for (how, from, to) in moves {
            look(&mut stage, from, to);
            let shades = probe.shades(&stage, &points);
            if let Some((_, before, last)) = last.as_ref().filter(|(before, ..)| *before == how) {
                let moved = moved_texels(&stage, origin + *before, origin + from);
                let (samples, off, worst) = found.entry(how).or_default();
                for (now, before) in shades.iter().zip(last) {
                    let inner = now.cascade().min(before.cascade()) as usize;
                    let faded = match now.cascade() == before.cascade() {
                        true => 0.0,
                        false => 0.01 * moved[inner],
                    };
                    let change = ((now.sun - before.sun).abs() - faded).max(0.0);
                    *samples += 1;
                    *off += usize::from(change > 1.0 / 255.0);
                    *worst = worst.max(change);
                }
            }
            last = Some((how, from, shades));
        }
        for (how, (samples, off, worst)) in found {
            eprintln!("{origin} {how}: {off} of {samples} samples, at most {worst}");
            match how {
                "turn" => assert_eq!(worst, 0.0, "{origin} {how}"),
                _ => assert!(off * 200 <= samples && worst <= 0.05, "{origin} {how}"),
            }
        }
    }
}

/// How far each box moves when the camera goes from one place to another, in its
/// texels along the axis where that is most.
fn moved_texels(stage: &Stage, from: Vec3, to: Vec3) -> [f32; CASCADES] {
    let [from, to] = [from, to].map(|camera| {
        let of_camera = |cascade: Cascade| cascade.texels_from_middle(from - camera);
        cascades_around(LIGHT, Vec3::Z, camera, &stage.shadows).map(of_camera)
    });
    std::array::from_fn(|i| (to[i] - from[i]).abs().max_element())
}

/// A plane through a point, as the sun sees it: `degrees` high over it, with the map's
/// axes along the plane's slope or at 45° to it.
struct Slope {
    normal: Vec3,
    /// Along the plane, towards the sun.
    ahead: Vec3,
}

impl Slope {
    fn new(degrees: f32, turned: bool) -> Self {
        let to_sun = -LIGHT.normalize();
        let right = to_sun.cross(Vec3::Z).normalize();
        let up = right.cross(to_sun);
        let along = if turned { (right + up).normalize() } else { up };
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self {
            normal: to_sun * sin + along * cos,
            ahead: to_sun * cos - along * sin,
        }
    }

    /// A box that stands on the plane, `ahead` its x axis.
    fn standing(&self, foot: Vec3, size: Vec3) -> Mat4 {
        let side = self.normal.cross(self.ahead);
        let axes = Mat3::from_cols(self.ahead, side, self.normal);
        Mat4::from_translation(foot + self.normal * size.z / 2.0)
            * Mat4::from_mat3(axes)
            * Mat4::from_scale(size)
    }

    /// The plane, as the top of a box.
    fn floor(&self, at: Vec3) -> Mat4 {
        self.standing(at - self.normal, Vec3::new(3000.0, 3000.0, 1.0))
    }
}

/// Along the light's axes, by numbers that come from the roadmap and not from the
/// shader: in every cascade the first 892 texels from the camera are its own, the next
/// 128 fade into the next one, and 4 are left for the filter. All of it lies in the
/// shadow of a roof, so the sun shows what no cascade shades.
#[test]
fn each_cascade_fades_into_the_next_at_its_border() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [roof] = some_entities();
    let to_sun = -LIGHT.normalize();
    let right = to_sun.cross(Vec3::Z).normalize();
    let up = right.cross(to_sun);
    // At the origin the boxes are centred on the camera to the millimetre.
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.look_at(Vec3::ZERO, Vec3::X);
    let model = Mat4::from_translation(to_sun * 700.0)
        * Mat4::from_mat3(Mat3::from_cols(right, up, to_sun))
        * Mat4::from_scale(Vec3::new(2000.0, 2000.0, 1.0));
    stage.draw(&camera.view(), &[thing(roof, &cube, model)]);

    let mut points = Vec::new();
    let mut expected = Vec::new();
    for axis in [right, -right, up, -up, to_sun, -to_sun] {
        for degrees in [5.0, 30.0, 90.0] {
            let normal = Slope::new(degrees, false).normal;
            for (cascade, texel) in texels(&stage).into_iter().enumerate() {
                for (distance, own) in [
                    (400.0, 1.0),
                    (891.0, 1.0),
                    (924.0, 0.75),
                    (956.0, 0.5),
                    (988.0, 0.25),
                    (1021.0, 0.0),
                ] {
                    let position = axis * distance * texel;
                    points.push(Point { position, normal });
                    let mut cascades = [0.0; CASCADES + 1];
                    (cascades[cascade], cascades[cascade + 1]) = (own, 1.0 - own);
                    expected.push(cascades);
                }
            }
        }
    }
    let shades = probe.shades(&stage, &points);
    for ((point, shade), expected) in points.iter().zip(shades).zip(expected) {
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let cascades = shade.cascades.iter().zip(expected);
        assert!(
            cascades.clone().all(|(a, b)| near(*a, b)) && near(shade.sun, expected[CASCADES]),
            "{point:?}: {shade:?}, not {expected:?}"
        );
    }
}

/// The least that is left of the sun in each cascade, and past them, on a plane around
/// a point. Not a number where the plane has none of a cascade.
fn least_sun(stage: &Stage, probe: &Probe, at: Vec3, plane: &Slope) -> [f32; 5] {
    let side = plane.normal.cross(plane.ahead);
    let mut points = Vec::new();
    for half in halves(stage) {
        for i in 0..10_000 {
            // Not in step with the texels.
            let place = Vec2::new((i % 100) as f32 - 49.3, (i / 100) as f32 - 49.6);
            let place = place * half * 1.013 / 50.0;
            points.push(Point {
                position: at + plane.ahead * place.x + side * place.y,
                normal: plane.normal,
            });
        }
    }
    let mut least = [f32::NAN; 5];
    for shade in probe.shades(stage, &points) {
        let least = &mut least[shade.cascade() as usize];
        *least = least.min(shade.sun);
    }
    least
}

/// With the sun of a sky, from the morning to the evening, straight overhead among them.
#[test]
fn the_ground_is_fully_lit_all_day() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor, roof] = some_entities();
    let at = Vec3::new(30.0, 20.0, 5.0);
    let ground = Slope {
        normal: Vec3::Z,
        ahead: Vec3::X,
    };
    for tilt in [0.0, 30.0] {
        for hour in [6.5, 7.0, 9.0, 11.9, 12.0, 12.1, 15.0, 17.5] {
            let sky = Sky {
                hour,
                tilt,
                ..Sky::default()
            };
            let drawn = DrawnSky::new(Arc::new(Atmosphere::new(&sky)), &sky, Vec3::ONE);
            let light = drawn.light;
            stage.light.directional_light_dir = (-light.path.to_sun).into();
            stage.sky = Some(drawn);
            stage.draw(&walker(at), &[thing(floor, &cube, ground.floor(at))]);
            let least = least_sun(&stage, &probe, at, &ground);
            assert!(
                least.iter().all(|sun| *sun >= 0.999),
                "{tilt} {hour}: {least:?}"
            );

            // And there is a shadow where one belongs.
            let model = Mat4::from_translation(at + light.path.to_sun * 30.0)
                * Mat4::from_scale(Vec3::splat(3.0));
            let roof = thing(roof, &cube, model);
            stage.draw(&walker(at), &[thing(floor, &cube, ground.floor(at)), roof]);
            let under = Point {
                position: at,
                normal: Vec3::Z,
            };
            let shade = &probe.shades(&stage, &[under])[0];
            assert!(shade.sun < 0.01, "{tilt} {hour}: {shade:?}");
        }
    }
}

#[test]
fn a_floor_alone_is_fully_lit() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor] = some_entities();
    let mut wrong = Vec::new();
    for degrees in [5.0, 10.0, 20.0, 30.0, 45.0, 60.0, 75.0, 90.0] {
        for turned in [false, true] {
            let slope = Slope::new(degrees, turned);
            let at = Vec3::new(30.0, 20.0, 5.0);
            let things = [thing(floor, &cube, slope.floor(at))];
            stage.draw(&walker(at), &things);
            let least = least_sun(&stage, &probe, at, &slope);
            eprintln!("{degrees}°, turned {turned}: {least:?}");
            if least.iter().any(|sun| *sun < 0.999) {
                wrong.push((degrees, turned, least));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_shadow_starts_at_the_foot_of_its_box() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor, a_box] = some_entities();
    let mut wrong = Vec::new();
    for degrees in [5.0, 10.0, 20.0, 30.0, 45.0, 60.0] {
        for turned in [false, true] {
            let slope = Slope::new(degrees, turned);
            let eye = Vec3::new(30.0, 20.0, 5.0);
            let side = slope.normal.cross(slope.ahead);
            let mut most = [0.0f32; CASCADES];
            for (cascade, most) in most.iter_mut().enumerate() {
                let texel = texels(&stage)[cascade];
                let foot = eye + side * halves(&stage)[cascade] * 0.6;
                let size = Vec3::splat(24.0 * texel);
                let things = [
                    thing(floor, &cube, slope.floor(eye)),
                    thing(a_box, &cube, slope.standing(foot, size)),
                ];
                stage.draw(&walker(eye), &things);
                let points = (0..26 * 16).map(|i| {
                    let from_box = 0.1 + (i % 26) as f32 * 0.116;
                    let along = (i / 26) as f32 - 7.5;
                    Point {
                        position: foot - slope.ahead * (size.x / 2.0 + from_box * texel)
                            + side * along * texel,
                        normal: slope.normal,
                    }
                });
                for shade in probe.shades(&stage, &points.collect::<Vec<_>>()) {
                    assert_eq!(shade.cascade(), cascade as f32);
                    *most = most.max(shade.sun);
                }
            }
            eprintln!("{degrees}°, turned {turned}: {most:?}");
            if most.iter().any(|sun| *sun >= 0.5) {
                wrong.push((degrees, turned, most));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The filter reaches from the floor into the lit wall beside it, so the corner is
/// darker than it should be, over 4 texels. This is how much of that is known.
#[test]
fn a_lit_corner_is_only_a_little_darker() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor, a_box] = some_entities();
    for degrees in [5.0, 10.0, 20.0, 30.0, 45.0, 60.0, 75.0] {
        for turned in [false, true] {
            let slope = Slope::new(degrees, turned);
            let eye = Vec3::new(30.0, 20.0, 5.0);
            let side = slope.normal.cross(slope.ahead);
            for cascade in 0..CASCADES {
                let texel = texels(&stage)[cascade];
                let foot = eye + side * halves(&stage)[cascade] * 0.6;
                let size = Vec3::splat(24.0 * texel);
                let things = [
                    thing(floor, &cube, slope.floor(eye)),
                    thing(a_box, &cube, slope.standing(foot, size)),
                ];
                stage.draw(&walker(eye), &things);
                let least = |from: f32| {
                    let points = (0..320).map(|i| Point {
                        position: foot
                            + slope.ahead
                                * (size.x / 2.0 + (from + (i % 20) as f32 * 0.05) * texel)
                            + side * ((i / 20) as f32 - 7.5) * texel,
                        normal: slope.normal,
                    });
                    let shades = probe.shades(&stage, &points.collect::<Vec<_>>());
                    shades.iter().map(|shade| shade.sun).fold(1.0, f32::min)
                };
                let (corner, open) = (least(0.01), least(4.0));
                eprintln!("{degrees}°, turned {turned}, {cascade}: {corner}, then {open}");
                assert!(corner > 0.7, "{degrees}°, turned {turned}: {corner}");
                assert!(open > 0.999, "{degrees}°, turned {turned}: {open}");
            }
        }
    }
}

/// To the side, behind the camera, and far towards the sun.
#[test]
fn a_caster_is_drawn_in_the_cascades_that_hold_it() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [caster] = some_entities();
    let to_sun = -LIGHT.normalize();
    let side = to_sun.cross(Vec3::Z).normalize();
    let eye = Vec3::new(30.0, 20.0, 5.0);
    let camera = walker(eye);
    // The camera looks along x.
    let behind = Vec3::NEG_X;
    for (cascade, half) in halves(&stage).into_iter().enumerate() {
        let far = to_sun * (CASTER_REACH + half * 0.9);
        for (at, up) in [
            (side * half * 0.7, Vec3::ZERO),
            (behind * half * 0.8, Vec3::ZERO),
            (side * half * 0.7, far),
        ] {
            let at = camera.position + at;
            let size = 24.0 * texels(&stage)[cascade];
            let model = Mat4::from_translation(at + up) * Mat4::from_scale(Vec3::splat(size));
            stage.draw(&camera, &[thing(caster, &cube, model)]);
            let seen: Vec<u32> = stage.seen().iter().map(|view| view.instances).collect();
            // It is wide enough to draw where it has four texels.
            let least = texels(&stage).map(|texel| texel * 4.0);
            let holds = |i: usize| u32::from(i >= cascade && size >= least[i]);
            assert_eq!(seen[1..], [0, 1, 2, 3].map(holds), "{at} {up}");

            let below = Point {
                position: at - to_sun * size,
                normal: to_sun,
            };
            let beside = Point {
                position: below.position + side * size * 1.5,
                ..below
            };
            let shades = probe.shades(&stage, &[below, beside]);
            assert_eq!(
                [shades[0].cascade(), shades[1].cascade()],
                [cascade as f32; 2]
            );
            assert!(shades[0].sun < 0.01, "{at} {up}: {}", shades[0].sun);
            assert!(shades[1].sun > 0.99, "{at} {up}: {}", shades[1].sun);
        }
    }

    // Nothing reaches this far.
    let half = halves(&stage)[CASCADES - 1];
    let model = Mat4::from_translation(eye + to_sun * (CASTER_REACH + half + 5.0));
    stage.draw(&camera, &[thing(caster, &cube, model)]);
    assert!(stage.seen().iter().all(|view| view.instances == 0));
}

#[test]
fn a_low_sun_shades_400_m_away() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor, a_box] = some_entities();
    let slope = Slope::new(5.0, false);
    let eye = Vec3::new(30.0, 20.0, 5.0);
    let side = slope.normal.cross(slope.ahead);
    for direction in [slope.ahead, -slope.ahead, side, -side] {
        let foot = eye + direction * 400.0;
        let things = [
            thing(floor, &cube, slope.floor(eye)),
            thing(a_box, &cube, slope.standing(foot, Vec3::splat(10.0))),
        ];
        stage.draw(&walker(eye), &things);
        let at = |along: f32| Point {
            position: foot + slope.ahead * along,
            normal: slope.normal,
        };
        let shades = probe.shades(&stage, &[at(-15.0), at(-40.0), at(15.0)]);
        let suns = [shades[0].sun, shades[1].sun, shades[2].sun];
        assert!(suns[0] < 0.1 && suns[1] < 0.1, "{direction}: {suns:?}");
        assert!(suns[2] > 0.99, "{direction}: {suns:?}");
    }
}

/// `MeshRenderer::cast_shadows` and `receive_shadows`.
#[test]
fn an_instance_can_cast_no_shadow_and_receive_none() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let entities: [_; 2] = some_entities();
    let [floor, a_box] = entities;
    let slope = Slope::new(30.0, false);
    let foot = Vec3::new(30.0, 20.0, 5.0);
    let things = [
        thing(floor, &cube, slope.floor(foot)),
        thing(a_box, &cube, slope.standing(foot, Vec3::ONE)),
    ];
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.look_at(foot + slope.normal * 8.0, foot);
    let camera = camera.view();
    let behind = Point {
        position: foot - slope.ahead,
        normal: slope.normal,
    };
    // The picture, how many instances each view sees, and the sun behind the box.
    let mut look = |shadow: bool, not_casting: &[hecs::Entity], not_receiving: &[hecs::Entity]| {
        stage.light.shadow_enabled = f32::from(u8::from(shadow));
        stage.not_casting = not_casting.to_vec();
        stage.not_receiving = not_receiving.to_vec();
        stage.draw(&camera, &things);
        let seen: Vec<u32> = stage.seen().iter().map(|view| view.instances).collect();
        let sun = shadow.then(|| probe.shades(&stage, &[behind])[0].sun);
        (stage.picture(), seen, sun)
    };
    let (lit, ..) = look(false, &[], &[]);
    let (shaded, seen, sun) = look(true, &[], &[]);
    assert!(shaded != lit && sun < Some(0.01), "{sun:?}");
    // The box is less than four texels of the last cascade.
    assert_eq!(seen, [2, 2, 2, 2, 1]);

    let (picture, seen, sun) = look(true, &[a_box], &[]);
    assert_eq!((seen, sun), (vec![2, 1, 1, 1, 1], Some(1.0)));
    assert!(picture == lit, "nothing casts a shadow on the floor");

    let (picture, seen, _) = look(true, &[floor], &[]);
    assert_eq!(seen, [2, 1, 1, 1, 0]);
    assert!(picture == shaded, "what casts none can receive one");

    let (picture, seen, sun) = look(true, &[], &[floor]);
    assert!(sun < Some(0.01), "the shadow is there: {sun:?}");
    // The box is less than four texels of the last cascade.
    assert_eq!(seen, [2, 2, 2, 2, 1]);
    assert!(picture == lit, "but the floor does not receive it");
    let (picture, ..) = look(true, &[], &[a_box]);
    assert!(picture == shaded, "the floor does");
}

/// From the foot of the picture to the sky.
#[test]
fn the_debug_view_colours_the_cascades() {
    let Some((mut stage, _, cube)) = sunny() else {
        return;
    };
    let [floor] = some_entities();
    let model = Mat4::from_scale(Vec3::new(3000.0, 3000.0, 1.0));
    let things = [thing(floor, &cube, model)];
    // High enough for the floor past the last cascade to be more than a pixel.
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.look_at(Vec3::Z * 8.0, Vec3::new(15.0, 0.0, 3.0));
    camera.far = 5000.0;
    stage.debug_view = DebugView::Cascades;
    stage.settings.bloom_enabled = false;
    let column = |stage: &mut Stage| -> Vec<[u8; 3]> {
        stage.draw(&camera.view(), &things);
        let picture = stage.picture();
        let rows = picture.chunks(SIZE[0] as usize).rev();
        let mut column: Vec<_> = rows.map(|row| row[SIZE[0] as usize / 2]).collect();
        column.dedup();
        column.into_iter().map(|[b, g, r, _]| [r, g, b]).collect()
    };
    let shown = column(&mut stage);
    let colors = [
        [204, 51, 51],
        [51, 179, 51],
        [51, 102, 230],
        [204, 179, 51],
        [26; 3],
        [0; 3],
    ];
    let near = |a: &[u8; 3], b: &[u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
    let places = colors.map(|color| shown.iter().position(|shown| near(shown, &color)));
    assert!(
        places.iter().all(Option::is_some),
        "{places:?} of {shown:?}"
    );
    assert!(places.is_sorted(), "{places:?} of {shown:?}");

    stage.light.shadow_enabled = 0.0;
    let shown = column(&mut stage);
    assert!(near(&shown[0], &[26; 3]), "no shadow: {shown:?}");
}

/// Somebody 1.8 m tall with arms as thin as 8 cm, of 49,152 triangles on 3 bones. With
/// a `pose`, the bones have moved the vertices, and the mesh has none and no coarser
/// levels.
fn figure(stage: &Stage, pose: Option<&[Mat4; 3]>) -> (GpuMesh, Vec<Vertex3D>) {
    // Where each part is, and how large.
    let parts = [
        ([0.0, 0.0, 1.66], [0.18, 0.18, 0.26]),
        ([0.0, 0.0, 1.2], [0.24, 0.4, 0.7]),
        ([0.0, 0.28, 1.15], [0.08, 0.08, 0.7]),
        ([0.0, -0.28, 1.15], [0.08, 0.08, 0.7]),
        ([0.0, 0.1, 0.45], [0.12, 0.12, 0.9]),
        ([0.0, -0.1, 0.45], [0.12, 0.12, 0.9]),
    ];
    let (ball, triangles) = skinned_ball();
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (at, size) in parts.map(|(at, size)| (Vec3::from(at), Vec3::from(size))) {
        let first = vertices.len() as u32;
        indices.extend(triangles.iter().map(|i| first + i));
        vertices.extend(ball.iter().map(|vertex| {
            let on_ball = Vec3::from(vertex.position);
            let (position, normal) = (at + on_ball * size, (on_ball / size).normalize());
            let bone = pose.map(|pose| pose[vertex.joint_indices[0] as usize]);
            let moved = bone.unwrap_or(Mat4::IDENTITY);
            Vertex3D {
                position: moved.transform_point3(position).into(),
                normal: moved.transform_vector3(normal).into(),
                joint_indices: bone.map_or(vertex.joint_indices, |_| [0; 4]),
                ..*vertex
            }
        }));
    }
    let (middle, half) = (Vec3::Z * 0.9, Vec3::new(0.2, 0.4, 0.95));
    let (from, to) = (middle - half, middle + half);
    let store = &stage.gpu.geometry;
    let mesh = match pose {
        Some(_) => store.add(&vertices, &indices).map(|geometry| GpuMesh {
            geometry,
            center: middle,
            radius: 1.1,
            aabb_min: from,
            aabb_max: to,
        }),
        None => GpuMesh::new(store, &vertices, &indices, middle, 1.1, from, to),
    };
    (mesh.expect("a mesh"), vertices)
}

/// The shadow of its coarse levels, on the floor and on the figure itself, against that
/// of every triangle.
#[test]
fn a_coarse_figure_has_the_shadow_of_the_whole_one() {
    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let [floor, somebody] = some_entities();
    // The upper half of each part leans forward, the lower one back.
    let lean =
        |angle: f32, x: f32| Mat4::from_translation(Vec3::X * x) * Mat4::from_rotation_y(angle);
    let bones = [Mat4::IDENTITY, lean(0.3, 0.05), lean(-0.2, 0.1)];
    let (whole, vertices) = figure(&stage, Some(&bones));
    let (coarse, _) = figure(&stage, None);
    let eye = Vec3::new(30.0, 20.0, 5.0);
    for degrees in [15.0, 45.0, 80.0] {
        let slope = Slope::new(degrees, false);
        let side = slope.normal.cross(slope.ahead);
        for cascade in 1..CASCADES {
            let foot = eye + side * halves(&stage)[cascade] * 0.6;
            let place = slope.standing(foot, Vec3::ONE) * Mat4::from_translation(Vec3::NEG_Z * 0.5);
            // Around the foot, and twice as far as the shadow is long.
            let long = 1.8 / degrees.to_radians().tan() * 2.0 + 1.0;
            let ground = (0..4096).map(|i| {
                let (x, y) = ((i / 64) as f32 / 64.0, (i % 64) as f32 / 64.0);
                Point {
                    position: foot - slope.ahead * (x * long - 0.5) + side * (y - 0.5) * 3.0,
                    normal: slope.normal,
                }
            });
            let skin = vertices.iter().step_by(7).map(|vertex| Point {
                position: place.transform_point3(vertex.position.into()),
                normal: place.transform_vector3(vertex.normal.into()),
            });
            let points: Vec<_> = ground.chain(skin).collect();
            let mut shades = |mesh, palette, forced_level| {
                stage.list.forced_level = forced_level;
                let ground = thing(floor, &cube, slope.floor(eye));
                let mut figure = thing(somebody, mesh, place);
                figure.palette = palette;
                stage.draw(&walker(eye), &[ground, figure]);
                let triangles = stage.seen()[1 + cascade].triangles;
                (probe.shades(&stage, &points), triangles)
            };
            // What bones do not move is not drawn where it has less than four texels.
            let (of_whole, all) = shades(&whole, &[], Some(0));
            let (of_coarse, some) = shades(&coarse, &bones[..], None);
            assert!(some < all / 2, "{cascade}: {some} triangles of {all}");
            let to_sun = -LIGHT.normalize();
            for (what, range) in [("floor", 0..4096), ("skin", 4096..points.len())] {
                let (mut most, mut sum, mut shadow) = (0.0f32, 0.0, 0.0);
                for i in range.clone() {
                    // The light does not reach what faces away.
                    let facing = points[i].normal.dot(to_sun).max(0.0);
                    let off = (of_coarse[i].sun - of_whole[i].sun).abs() * facing;
                    most = most.max(off);
                    sum += off;
                    shadow += (1.0 - of_whole[i].sun) * facing;
                }
                let mean = sum / range.len() as f32;
                eprintln!("{degrees}°, {cascade}, {what}: {most} at most, {mean} on average");
                assert!(most < 0.12 && mean < 0.01, "{degrees}°, {cascade}, {what}");
                // Texels of half a metre show nothing of somebody on the floor.
                assert!(
                    shadow > 1.0 || cascade == 3,
                    "{degrees}°, {cascade}: a shadow"
                );
            }
        }
    }
}

#[test]
fn props_have_the_same_picture_motion_and_shadow_as_entities() {
    use crate::engine::rendering::rendering_3d::PropArena;
    use game_shared::props::Prop;

    let Some((mut stage, probe, cube)) = sunny() else {
        return;
    };
    let origin = Vec3::new(2000.0, -3000.0, 40.0);
    let at = |y| Prop {
        place: origin + Vec3::new(6.0, y, 1.7),
        size: 1.25,
        heading: Vec2::new(0.6, 0.8),
        kind: 1,
    };
    let props = [at(-2.0), at(2.0), at(0.0)];
    let [a, b, c] = some_entities();
    let things = [a, b, c]
        .into_iter()
        .zip(props)
        .map(|(entity, prop)| thing(entity, &cube, prop.matrix()))
        .collect::<Vec<_>>();
    let mut material = stage.materials.fallback().clone();
    material.base_color_factor = [0.2, 0.6, 0.8, 1.0];
    stage.materials.insert("stone", Some(material), Vec::new());
    stage.materials.update().unwrap();
    stage.material = stage.materials.index("stone").unwrap();
    let points: Vec<_> = (-32..32)
        .map(|i| Point {
            position: props[0].place + LIGHT * 2.0 + Vec3::Y * (i as f32 * 0.05),
            normal: -LIGHT,
        })
        .collect();
    let picture = |stage: &Stage| {
        let shade: Vec<_> = probe.shades(stage, &points).iter().map(|p| p.sun).collect();
        (stage.picture(), stage.velocity(), shade)
    };
    let camera = |frame: usize| walker(origin + Vec3::Y * (0.1 * frame as f32));
    let mut reference = Vec::new();
    for frame in 0..4 {
        let first = usize::from(frame == 2);
        stage.draw(&camera(frame), &things[first..]);
        reference.push(picture(&stage));
    }
    assert!(reference[0].2.iter().any(|&s| s < 0.1));
    assert!(reference[0].2.iter().any(|&s| s > 0.9));
    assert!(super::longest(&reference[1].1) > 1.0);

    stage.renderer.forget_last_frame();
    let world = || {
        PropArena::new(
            stage.gpu.geometry.clone(),
            // The first is of another material, and there is none.
            &[(0, &cube); 2],
            [&[0, 1][..]; 2],
            Vec3::ZERO,
        )
        .unwrap()
    };
    let mut arena = world();
    for (id, &prop) in props[..2].iter().enumerate() {
        arena
            .add(arena.stager().stage(id, vec![prop]).unwrap())
            .unwrap();
    }
    for (frame, (color, velocity, shadow)) in reference.into_iter().enumerate() {
        if frame == 2 {
            arena.hide(0).unwrap();
        }
        if frame == 3 {
            arena.show(0).unwrap();
        }
        stage.props = Some(
            arena
                .frame(stage.list.forced_level, vec![0, stage.material])
                .unwrap(),
        );
        stage.draw(&camera(frame), &things[2..]);
        assert_eq!(stage.seen()[0].instances, if frame == 2 { 2 } else { 3 });
        let (rgb, motion, shade) = picture(&stage);
        assert!(rgb == color, "color in frame {frame}");
        assert!(motion == velocity, "velocity in frame {frame}");
        assert_eq!(shade, shadow, "shadow in frame {frame}");
    }

    // The world goes in the frame in which nothing casts a shadow any more.
    let props = stage.props.take().expect("the last frame's");
    let buffer = Arc::downgrade(props.snapshot.buffer().buffer());
    drop((arena, props));
    stage.light.shadow_enabled = 0.0;
    for frame in 4..8 {
        stage.draw(&camera(frame), &things);
    }
    assert_eq!(buffer.strong_count(), 0, "something still has its memory");
}
