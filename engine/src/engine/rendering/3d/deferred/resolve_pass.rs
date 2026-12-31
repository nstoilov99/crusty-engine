//! Temporal anti-aliasing: each frame is drawn moved by another part of a pixel, and joins
//! the mean of the last ones (`resolve.frag`), before bloom, exposure and tone mapping. The
//! mean may have more pixels than a frame: the frames then fill them in turn.

use super::frame_uniforms::FrameSetRing;
use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::GpuAllocator;
use glam::{DVec2, Vec2};
use std::error::Error;
use std::sync::Arc;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CopyImageInfo, RenderPassBeginInfo, SubpassBeginInfo, SubpassEndInfo,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::graphics::viewport::Viewport;
use vulkano::pipeline::{GraphicsPipeline, Pipeline, PipelineBindPoint};
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo};

mod vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/composite.vert.spv",
    }
}

mod fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/resolve.frag.spv",
    }
}

/// So many places in a pixel of the picture, one after the other.
const PLACES: f32 = 8.0;

/// The jitter of each frame after a cut, in pixels of the scene, and then again: the sequence
/// of Halton, which fills the pixel evenly after any number of frames. `scale` is how many
/// pixels of the scene are for one of the picture.
fn places(scale: Vec2) -> Vec<Vec2> {
    let part = |index: u32, base: u32| {
        let (mut rest, mut digit, mut sum) = (index + 1, 1.0, 0.0);
        while rest > 0 {
            digit /= base as f32;
            sum += digit * (rest % base) as f32;
            rest /= base;
        }
        sum
    };
    let count = (PLACES / (scale.x * scale.y)).round() as u32;
    let places: Vec<Vec2> = (0..count)
        .map(|index| Vec2::new(part(index, 2), part(index, 3)))
        .collect();
    // That of the pixel would move the mean by up to a twentieth of it.
    let middle = places.iter().map(|place| place.as_dvec2()).sum::<DVec2>() / count as f64;
    let middle = middle.as_vec2();
    places.iter().map(|&place| place - middle).collect()
}

/// The mean of the frames up to one of them.
struct History {
    picture: Arc<ImageView>,
    /// How far the scene was, how many frames are in the mean, and what was thin there.
    surface: Arc<ImageView>,
}

/// Reads one history and writes the other.
struct Turn {
    reads: Arc<DescriptorSet>,
    writes: Arc<Framebuffer>,
    picture: Arc<Image>,
}

/// Made for one size, when a frame needs it, and anew after a frame that was recorded and not
/// submitted, for the reason that `OutlinePass::forget_mask` gives.
pub struct Resolve {
    pipeline: Arc<GraphicsPipeline>,
    turns: [Turn; 2],
    /// By slot of the frame.
    frame_sets: Vec<Arc<DescriptorSet>>,
    /// Gets the result.
    result: Arc<ImageView>,
    places: Vec<Vec2>,
    /// So many in a row, up to the last one.
    frames: u32,
}

impl Resolve {
    /// Of `hdr`, which has the size of `velocity` and `depth`, into `result`, which may be
    /// `hdr` itself or a larger image.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &Arc<Device>,
        allocator: &Arc<GpuAllocator>,
        sets: &Arc<StandardDescriptorSetAllocator>,
        frame: &FrameSetRing,
        hdr: &Arc<ImageView>,
        result: &Arc<ImageView>,
        velocity: &Arc<ImageView>,
        depth: &Arc<ImageView>,
    ) -> Result<Self, Box<dyn Error>> {
        const PICTURE: Format = Format::R16G16B16A16_SFLOAT;
        const SURFACE: Format = Format::R16G16B16A16_SFLOAT;
        let render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                picture: {
                    format: PICTURE,
                    samples: 1,
                    load_op: DontCare,
                    store_op: Store,
                },
                surface: {
                    format: SURFACE,
                    samples: 1,
                    load_op: DontCare,
                    store_op: Store,
                }
            },
            pass: {
                color: [picture, surface],
                depth_stencil: {}
            }
        )?;
        let main = |module: Arc<vulkano::shader::ShaderModule>| {
            module.entry_point("main").ok_or("a shader has no main")
        };
        let (pipeline, layout) = PassPipelineBuilder::new(
            device.clone(),
            render_pass.clone(),
            main(vs::load(device.clone())?)?,
            main(fs::load(device.clone())?)?,
        )
        .build()?;

        let image = |format| -> Result<Arc<ImageView>, Box<dyn Error>> {
            let info = ImageCreateInfo {
                format,
                extent: result.image().extent(),
                usage: ImageUsage::COLOR_ATTACHMENT
                    | ImageUsage::SAMPLED
                    | ImageUsage::TRANSFER_SRC,
                ..Default::default()
            };
            let image = Image::new(allocator.clone(), info, AllocationCreateInfo::default())?;
            Ok(ImageView::new_default(image)?)
        };
        let history = || -> Result<History, Box<dyn Error>> {
            Ok(History {
                picture: image(PICTURE)?,
                surface: image(SURFACE)?,
            })
        };
        let histories = [history()?, history()?];
        // Not every GPU filters a depth.
        let exact = Sampler::new(device.clone(), SamplerCreateInfo::default())?;
        let smooth = SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            ..Default::default()
        };
        let smooth = Sampler::new(device.clone(), smooth)?;
        let turn = |last: &History, next: &History| -> Result<Turn, Box<dyn Error>> {
            let read = |binding, image: &Arc<ImageView>, sampler: &Arc<Sampler>| {
                WriteDescriptorSet::image_view_sampler(binding, image.clone(), sampler.clone())
            };
            Ok(Turn {
                reads: DescriptorSet::new(
                    sets.clone(),
                    layout.set_layouts()[0].clone(),
                    [
                        read(0, hdr, &exact),
                        read(1, velocity, &exact),
                        read(2, depth, &exact),
                        read(3, &last.picture, &smooth),
                        read(4, &last.surface, &exact),
                    ],
                    [],
                )?,
                writes: Framebuffer::new(
                    render_pass.clone(),
                    FramebufferCreateInfo {
                        attachments: vec![next.picture.clone(), next.surface.clone()],
                        ..Default::default()
                    },
                )?,
                picture: next.picture.image().clone(),
            })
        };
        let [a, b] = &histories;
        let size = |view: &Arc<ImageView>| {
            let [width, height, _] = view.image().extent();
            Vec2::new(width as f32, height as f32)
        };
        Ok(Self {
            turns: [turn(b, a)?, turn(a, b)?],
            frame_sets: frame.sets(sets, &layout, 1)?,
            pipeline,
            places: places(size(hdr) / size(result)),
            result: result.clone(),
            frames: 0,
        })
    }

    /// The next frame, which goes on from the last one or not. Returns its jitter.
    pub fn begin(&mut self, has_last: bool) -> Vec2 {
        if !has_last {
            self.frames = 0;
        }
        self.places[self.frames as usize % self.places.len()]
    }

    /// The frame is recorded.
    pub fn end(&mut self) {
        self.frames += 1;
    }

    /// `resolve.frag`'s `out_surface` of the last frame.
    #[cfg(test)]
    pub fn surface(&self) -> &Arc<Image> {
        self.turns[(self.frames as usize + 1) % 2]
            .writes
            .attachments()[1]
            .image()
    }

    /// Takes the picture into the mean, and puts the mean in its place.
    pub fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        slot: usize,
    ) -> Result<(), Box<dyn Error>> {
        let turn = &self.turns[self.frames as usize % 2];
        let layout = self.pipeline.layout().clone();
        let viewport = Viewport {
            extent: turn.writes.extent().map(|side| side as f32),
            ..Default::default()
        };
        let params = fs::ResolveParams {
            has_last: (self.frames > 0).into(),
        };
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None, None],
                    ..RenderPassBeginInfo::framebuffer(turn.writes.clone())
                },
                SubpassBeginInfo::default(),
            )?
            .bind_pipeline_graphics(self.pipeline.clone())?
            .set_viewport(0, [viewport].into_iter().collect())?
            .set_scissor(0, [Default::default()].into_iter().collect())?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                layout.clone(),
                0,
                (turn.reads.clone(), self.frame_sets[slot].clone()),
            )?
            .push_constants(layout, 0, params)?;
        // Safety: the images and the buffer that the shader reads are bound.
        unsafe { builder.draw(3, 1, 0, 0)? };
        builder
            .end_render_pass(SubpassEndInfo::default())?
            .copy_image(CopyImageInfo::images(
                turn.picture.clone(),
                self.result.image().clone(),
            ))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_fill_the_pixel() {
        for (percent, count) in [(1.0, 8), (0.67, 18), (0.5, 32)] {
            let places = places(Vec2::splat(percent));
            assert_eq!(places.len(), count);
            fills_the_pixel(&places);
        }
    }

    fn fills_the_pixel(places: &[Vec2]) {
        for wanted in [(false, false), (false, true), (true, false), (true, true)] {
            let quarter = |place: &&Vec2| (place.x < 0.0, place.y < 0.0) == wanted;
            assert!(places.iter().any(|place| quarter(&place)), "{wanted:?}");
        }
        let middle = places.iter().sum::<Vec2>() / places.len() as f32;
        assert!(middle.abs().max_element() < 1e-6, "{middle}");
        assert!(places.iter().all(|place| place.abs().max_element() < 0.5));
    }
}
