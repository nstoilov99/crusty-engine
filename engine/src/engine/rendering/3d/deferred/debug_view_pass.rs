//! Shows one target of the frame instead of the picture.

use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::error::RenderError;
use std::sync::Arc;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout};
use vulkano::render_pass::RenderPass;

pub mod debug_view_vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/composite.vert.spv",
    }
}

pub mod debug_view_fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/debug_view.frag.spv",
    }
}

/// What a frame shows. `debug_view.frag` knows the views by their number
/// (its `VIEW_*` constants) and says what the colours mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugView {
    /// The picture.
    #[default]
    None = 0,
    Normal = 1,
    Albedo = 2,
    Material = 3,
    Depth = 4,
    Velocity = 5,
    /// Also computed when the settings have it off.
    Occlusion = 6,
    /// Which cascade of the sun's shadow map each point is in.
    Cascades = 7,
    /// How many point and spot lights reach each part of the view.
    Lights = 8,
    /// What comes to each point from everywhere else than the sun and the lamps.
    Indirect = 9,
}

impl DebugView {
    /// Every view with its name, as `--debug-view` takes it, and the label the
    /// editor shows, in the order of the numbers
    /// (`tests::all_is_in_the_order_of_the_numbers`). The palette and the key
    /// table come from this list.
    pub const ALL: [(Self, &'static str, &'static str); 10] = [
        (Self::None, "none", "None"),
        (Self::Normal, "normal", "Normal"),
        (Self::Albedo, "albedo", "Albedo"),
        (Self::Material, "material", "Material"),
        (Self::Depth, "depth", "Depth"),
        (Self::Velocity, "velocity", "Velocity"),
        (Self::Occlusion, "occlusion", "Ambient Occlusion"),
        (Self::Cascades, "cascades", "Shadow Cascades"),
        (Self::Lights, "lights", "Lights per Cluster"),
        (Self::Indirect, "indirect", "Indirect Light"),
    ];

    /// The digit that shows it in the viewport. 1 came last.
    pub const fn key(self) -> usize {
        match self {
            Self::None => 0,
            Self::Normal => 2,
            Self::Albedo => 3,
            Self::Material => 4,
            Self::Depth => 5,
            Self::Velocity => 6,
            Self::Occlusion => 7,
            Self::Cascades => 8,
            Self::Lights => 9,
            Self::Indirect => 1,
        }
    }
}

impl std::str::FromStr for DebugView {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        let found = Self::ALL.iter().find(|(_, n, _)| *n == name);
        found.map(|(view, _, _)| *view).ok_or_else(|| {
            let names = Self::ALL.map(|(_, name, _)| name).join(", ");
            format!("no view '{name}', only {names}")
        })
    }
}

/// Draws in place of the composite pass, to the same target.
pub struct DebugViewPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    /// Populated by `rebind()`.
    descriptor_set: Option<Arc<DescriptorSet>>,
}

impl DebugViewPass {
    pub fn new(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let sampler = Sampler::new(
            device.clone(),
            SamplerCreateInfo {
                mag_filter: Filter::Nearest,
                min_filter: Filter::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )?;
        let (pipeline, layout) = PassPipelineBuilder::new(
            device.clone(),
            render_pass,
            debug_view_vs::load(device.clone())?
                .entry_point("main")
                .ok_or("debug_view: no vertex shader")?,
            debug_view_fs::load(device)?
                .entry_point("main")
                .ok_or("debug_view: no fragment shader")?,
        )
        .build()?;
        Ok(Self {
            pipeline,
            layout,
            sampler,
            descriptor_set: None,
        })
    }

    pub fn pipeline(&self) -> Arc<GraphicsPipeline> {
        self.pipeline.clone()
    }

    pub fn layout(&self) -> Arc<PipelineLayout> {
        self.layout.clone()
    }

    /// `None` until `rebind()` runs.
    pub fn descriptor_set(&self) -> Option<&Arc<DescriptorSet>> {
        self.descriptor_set.as_ref()
    }
}

impl super::pass::DeferredPass for DebugViewPass {
    fn name(&self) -> &'static str {
        "debug_view"
    }

    fn rebind(&mut self, inputs: &super::pass::PassInputs) -> Result<(), RenderError> {
        let views = [
            &inputs.gbuffer_normal,
            &inputs.gbuffer_albedo,
            &inputs.gbuffer_material,
            &inputs.gbuffer_depth,
            &inputs.gbuffer_velocity,
            &inputs.ssao_blurred,
        ];
        let writes = (0..).zip(views).map(|(binding, view)| {
            WriteDescriptorSet::image_view_sampler(binding, view.clone(), self.sampler.clone())
        });
        let set = DescriptorSet::new(
            inputs.descriptor_set_allocator.clone(),
            self.layout.set_layouts()[0].clone(),
            writes,
            [],
        )
        .map_err(|e| RenderError::from(Box::<dyn std::error::Error>::from(e)))?;
        self.descriptor_set = Some(set);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::DebugView;

    /// The shader's `VIEW_*` constants and `pictures[view as usize]`
    /// in the renderer's tests count on it.
    #[test]
    fn all_is_in_the_order_of_the_numbers() {
        for (i, (view, name, _)) in DebugView::ALL.iter().enumerate() {
            assert_eq!(*view as usize, i, "{name}");
        }
    }
}
