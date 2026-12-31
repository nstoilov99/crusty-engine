//! Temporal anti-aliasing: each frame is drawn moved by another part of a pixel, and joins
//! the mean of the last ones (`resolve.frag`), before bloom, exposure and tone mapping.

use super::frame_uniforms::FrameSetRing;
use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::GpuAllocator;
use glam::Vec2;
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

/// So many places in the pixel, one after the other.
const PLACES: u32 = 8;

/// The middle of the places. That of the pixel would move the mean by a twentieth of it.
const MIDDLE: Vec2 = Vec2::new(0.4453125, 0.5);

/// The jitter of the frame that is `index` after a cut, in pixels: the sequence of Halton,
/// which fills the pixel evenly after any number of frames.
fn jitter(index: u32) -> Vec2 {
    let part = |base: u32| {
        let (mut rest, mut digit, mut sum) = (index % PLACES + 1, 1.0, 0.0);
        while rest > 0 {
            digit /= base as f32;
            sum += digit * (rest % base) as f32;
            rest /= base;
        }
        sum
    };
    Vec2::new(part(2), part(3)) - MIDDLE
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
    /// What is resolved, and gets the result.
    hdr: Arc<ImageView>,
    /// So many in a row, up to the last one.
    frames: u32,
}

impl Resolve {
    pub fn new(
        device: &Arc<Device>,
        allocator: &Arc<GpuAllocator>,
        sets: &Arc<StandardDescriptorSetAllocator>,
        frame: &FrameSetRing,
        hdr: &Arc<ImageView>,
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
                extent: hdr.image().extent(),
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
        Ok(Self {
            turns: [turn(b, a)?, turn(a, b)?],
            frame_sets: frame.sets(sets, &layout, 1)?,
            pipeline,
            hdr: hdr.clone(),
            frames: 0,
        })
    }

    /// The next frame, which goes on from the last one or not. Returns its jitter.
    pub fn begin(&mut self, has_last: bool) -> Vec2 {
        if !has_last {
            self.frames = 0;
        }
        jitter(self.frames)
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
                self.hdr.image().clone(),
            ))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_fill_the_pixel_and_come_again() {
        let places: Vec<Vec2> = (0..PLACES).map(jitter).collect();
        assert_eq!(jitter(PLACES), places[0]);
        for wanted in [(false, false), (false, true), (true, false), (true, true)] {
            let quarter = |place: &&Vec2| (place.x < 0.0, place.y < 0.0) == wanted;
            assert!(places.iter().any(|place| quarter(&place)), "{wanted:?}");
        }
        let middle = places.iter().sum::<Vec2>() / PLACES as f32;
        assert!(middle.abs().max_element() < 1e-6, "{middle}");
        assert!(places.iter().all(|place| place.abs().max_element() < 0.5));
    }
}
