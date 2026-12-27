//! The sun's shadow at points of the world, through the function that the
//! lighting shader calls.

use super::deferred_renderer::tests::{some_entities, Stage, Thing, SIZE};
use crate::engine::camera::Camera3D;
use glam::{Mat4, Vec3};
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
#[derive(Clone, Copy)]
struct Point {
    position: Vec3,
    normal: Vec3,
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

    /// How much sun each point gets in the frame that `stage` drew last.
    fn terms(&self, stage: &Stage, points: &[Point]) -> Vec<f32> {
        let gpu = &stage.gpu;
        let points = points.iter().map(|point| probe_cs::Point {
            position: point.position.extend(1.0).into(),
            normal: point.normal.extend(0.0).into(),
        });
        let points = buffer(stage, points);
        let terms = buffer(stage, (0..points.len() as usize).map(|_| 0f32));
        let shadow_pass = &stage.renderer.shadow_pass;
        let layouts = self.pipeline.layout().set_layouts();
        let set = |index: usize, writes: Vec<WriteDescriptorSet>| {
            let allocator = gpu.descriptor_set_allocator.clone();
            DescriptorSet::new(allocator, layouts[index].clone(), writes, []).expect("a set")
        };
        let (map, sampler) = (shadow_pass.shadow_map(), shadow_pass.shadow_sampler());
        let uniforms = stage.renderer.frame_uniforms.buffer(stage.slot).clone();
        let sets = [
            set(
                0,
                vec![
                    WriteDescriptorSet::buffer(0, points.clone()),
                    WriteDescriptorSet::buffer(1, terms.clone()),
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
            shadow_bias: stage.light.shadow_bias,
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
        // SAFETY: the shader stops at the end of the points, and there are as many terms.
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
        let terms = terms.read().expect("read");
        terms.to_vec()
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

/// The gate of M15: what rounding may change from one step of the camera to the
/// next.
#[test]
fn a_moving_camera_does_not_move_the_shadows() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    stage.light.directional_light_dir = Vec3::new(0.48, 0.36, -0.8).into();
    stage.light.shadow_bias = 0.005;
    stage.light.shadow_enabled = 1.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let entities: [_; 26] = some_entities();

    for origin in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
        // A floor, and boxes on it that are turned and as high as they are far.
        let mut things = vec![Thing {
            entity: entities[25],
            mesh: &cube,
            model: Mat4::from_translation(origin - Vec3::Z * 0.5)
                * Mat4::from_scale(Vec3::new(90.0, 90.0, 1.0)),
            palette: &[],
        }];
        for (i, &entity) in entities[..25].iter().enumerate() {
            let place = Vec3::new((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0, 0.0) * 9.0;
            let height = 1.0 + (i * 7 % 5) as f32;
            things.push(Thing {
                entity,
                mesh: &cube,
                model: Mat4::from_translation(origin + place + Vec3::Z * height / 2.0)
                    * Mat4::from_rotation_z(i as f32 * 0.37)
                    * Mat4::from_scale(Vec3::new(1.5, 1.0, height)),
                palette: &[],
            });
        }
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        let mut look = |stage: &mut Stage, from: Vec3, to: Vec3| {
            (camera.position, camera.target) = (origin + from, origin + to);
            stage.draw(&camera.view(), &things);
        };
        let start = Vec3::new(-8.0, 1.0, 1.7);
        look(&mut stage, start, Vec3::ZERO);

        // Points on the floor that a shadow's edge crosses, but for a few.
        let grid = (0..160_000).map(|i| Point {
            position: origin
                + Vec3::new((i % 400) as f32 - 199.5, (i / 400) as f32 - 199.5, 0.0) * 0.107,
            normal: Vec3::Z,
        });
        let grid: Vec<_> = grid.collect();
        let terms = probe.terms(&stage, &grid);
        let (edge, plain): (Vec<_>, Vec<_>) = grid
            .iter()
            .zip(&terms)
            .partition(|(_, term)| (0.02..0.98).contains(*term));
        let take = |from: &[(&Point, &f32)], count: usize| -> Vec<Point> {
            assert!(from.len() >= count, "{} points", from.len());
            let every = from.len() / count;
            from.iter()
                .step_by(every)
                .take(count)
                .map(|(p, _)| **p)
                .collect()
        };
        let points = [take(&edge, 800), take(&plain, 200)].concat();

        let mut moves = Vec::new();
        for step in 1..=100 {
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
        let mut last: Option<(&str, Vec<f32>)> = None;
        let mut found = std::collections::BTreeMap::<&str, (usize, usize, f32)>::new();
        for (how, from, to) in moves {
            look(&mut stage, from, to);
            let terms = probe.terms(&stage, &points);
            if let Some((_, last)) = last.as_ref().filter(|(before, _)| *before == how) {
                let (samples, off, worst) = found.entry(how).or_default();
                for (now, before) in terms.iter().zip(last) {
                    let change = (now - before).abs();
                    *samples += 1;
                    *off += usize::from(change > 1.0 / 255.0);
                    *worst = worst.max(change);
                }
            }
            last = Some((how, terms));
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
