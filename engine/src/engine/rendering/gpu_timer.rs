//! GPU time per render pass, from timestamp queries.
//!
//! One chain of marks: [`GpuTimer::start`] writes the first, and each pass
//! is followed by a [`GpuTimer::mark`]. A mark is written once all earlier
//! commands have finished, so a pass's time is the distance to the mark
//! before it, passes never overlap, and together they are the frame.
//!
//! vulkano writes a barrier earlier than the pass that needs it, at the
//! last place that had to wait. A layout change of one pass can so count
//! towards a pass before it; the frame's sum has them all, except for the
//! changes back to each image's resting layout at the very end.
//!
//! A mark holds nothing back. What follows the first one waits for it all the
//! same, because vulkano starts a command buffer with a barrier for the
//! images it uses.
//!
//! Only a headless run that asks for timings has one
//! (`OffscreenConfig::timings`): the queries of a frame are read back after
//! its fence, and only an offscreen frame waits for that.

use crate::engine::rendering::common::gpu_context::GpuContext;
use crate::engine::rendering::error::RenderError;
use std::sync::Arc;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer,
};
use vulkano::device::Queue;
use vulkano::query::{QueryPool, QueryPoolCreateInfo, QueryResultFlags, QueryType};
use vulkano::sync::PipelineStage;

/// Marks in one frame, the first included.
const MAX_MARKS: u32 = 32;

/// What one frame cost on the render thread and on the GPU.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct FrameTimings {
    /// The render thread's own work: from the frame's packet to the end of
    /// its submission, where vulkano checks every resource once more. The
    /// wait for the GPU is not in it.
    pub record_ms: f64,
    /// GPU time of every pass that ran, in the order they ran.
    pub passes: Vec<(String, f64)>,
}

/// The render thread's: it submits [`Self::start`]'s command buffer first, in
/// every timed frame, and reads after the frame's fence. The unsafe blocks
/// here rest on that, so nothing outside the crate can call this.
pub struct GpuTimer {
    pool: Arc<QueryPool>,
    /// Nanoseconds in one timestamp tick.
    period_ns: f64,
    valid_bits: u32,
    /// The pass each mark after the first closes.
    passes: Vec<String>,
}

type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

impl GpuTimer {
    pub(crate) fn new(queue: &Queue) -> Result<Self, RenderError> {
        let device = queue.device();
        let physical = device.physical_device();
        let family = &physical.queue_family_properties()[queue.queue_family_index() as usize];
        let valid_bits = family
            .timestamp_valid_bits
            .ok_or("this GPU's graphics queue has no timestamps")?;
        let pool = QueryPool::new(
            device.clone(),
            QueryPoolCreateInfo {
                query_count: MAX_MARKS,
                ..QueryPoolCreateInfo::query_type(QueryType::Timestamp)
            },
        )?;
        Ok(Self {
            pool,
            period_ns: physical.properties().timestamp_period.into(),
            valid_bits,
            passes: Vec::new(),
        })
    }

    /// The command buffer to submit before a frame's others. The frame before
    /// must have finished on the GPU.
    ///
    /// It is one of its own because vulkano moves barriers to the front of
    /// the command buffer they are in: a first mark in the frame's own
    /// buffer would come after them, and nothing would count them.
    pub(crate) fn start(
        &mut self,
        gpu: &GpuContext,
    ) -> Result<Arc<PrimaryAutoCommandBuffer>, RenderError> {
        self.passes.clear();
        let mut builder = AutoCommandBufferBuilder::primary(
            gpu.command_buffer_allocator.clone(),
            gpu.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        // SAFETY: the pool belongs to this timer, and the frame that used
        // it last has finished, so no command buffer has a query active.
        unsafe { builder.reset_query_pool(self.pool.clone(), 0..MAX_MARKS) }
            .map_err(|e| e.to_string())?;
        self.write(&mut builder, 0)?;
        Ok(builder.build()?)
    }

    /// The end of `pass`: everything recorded since the mark before is it.
    pub(crate) fn mark(&mut self, builder: &mut Builder, pass: &str) -> Result<(), RenderError> {
        // Mark 0 is the start, so this pass ends at the count so far plus one.
        let query = self.passes.len() as u32 + 1;
        if query >= MAX_MARKS {
            return Err("more passes than GpuTimer::MAX_MARKS".into());
        }
        self.write(builder, query)?;
        self.passes.push(pass.to_string());
        Ok(())
    }

    fn write(&self, builder: &mut Builder, query: u32) -> Result<(), RenderError> {
        // SAFETY: `start` reset every query of the pool, and each index is
        // written once per frame.
        unsafe { builder.write_timestamp(self.pool.clone(), query, PipelineStage::AllCommands) }
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Milliseconds per pass of the last frame, which must have finished.
    pub(crate) fn read(&self) -> Result<Vec<(String, f64)>, RenderError> {
        let mut ticks = vec![0u64; self.passes.len() + 1];
        // Not waiting: after the fence, a mark that is not there never comes.
        let flags = QueryResultFlags::empty();
        if !self
            .pool
            .get_results(0..ticks.len() as u32, &mut ticks, flags)?
        {
            return Err("a pass of the frame was not marked".into());
        }
        let times = durations_ms(&ticks, self.valid_bits, self.period_ns);
        Ok(self.passes.iter().cloned().zip(times).collect())
    }
}

/// The distance between neighbouring timestamps. Only the low `valid_bits`
/// of a timestamp count, and the counter wraps around at that width.
fn durations_ms(ticks: &[u64], valid_bits: u32, period_ns: f64) -> Vec<f64> {
    let mask = u64::MAX >> (64 - valid_bits.clamp(1, 64));
    ticks
        .windows(2)
        .map(|pair| (pair[1].wrapping_sub(pair[0]) & mask) as f64 * period_ns / 1e6)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::durations_ms;

    #[test]
    fn a_pass_takes_the_time_since_the_mark_before_it() {
        // 2 ns ticks: 500,000 of them are a millisecond.
        assert_eq!(
            durations_ms(&[1_000, 501_000, 501_000, 1_501_000], 64, 2.0),
            [1.0, 0.0, 2.0]
        );
        assert!(durations_ms(&[7], 64, 1.0).is_empty());
    }

    #[test]
    fn a_counter_that_wraps_around_still_measures() {
        let end_of_36_bits = (1u64 << 36) - 250_000;
        // Bits above the valid ones are undefined, so they are ignored.
        assert_eq!(
            durations_ms(&[end_of_36_bits, 750_000 | (1 << 40)], 36, 1.0),
            [1.0]
        );
    }
}
