//! Which frame goes on from the last one.

use crate::engine::camera::{CameraView, Shot};
use glam::Vec2;

/// Which frame is drawn, and how.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawing {
    /// One more than that of the frame before.
    pub frame: u64,
    pub shot: Shot,
    /// Moves the picture by so many render pixels, right and down. Zero is off.
    pub jitter: Vec2,
    /// This is one of the [`SAMPLES`](super::supersample::SAMPLES) drawings of one frame, in
    /// order. The last one leaves the whole frame in the target. The GPU must have finished
    /// one before the next is recorded: they share the frame's slot.
    pub sample: Option<u32>,
}

/// Decides whether a frame goes on from the last one, for all that is kept from one to the
/// next. It does if that was the frame before, the GPU got it, and it is of the same shot.
#[derive(Default)]
pub struct LastFrame {
    submitted: Option<Frame>,
    recorded: Option<Frame>,
}

struct Frame {
    number: u64,
    shot: Shot,
    camera: CameraView,
}

impl LastFrame {
    /// A frame is recorded: the camera of the last one, if this one goes on from it. The
    /// same for every sample of a frame.
    pub fn record(&mut self, drawing: &Drawing, camera: &CameraView) -> Option<CameraView> {
        self.recorded = Some(Frame {
            number: drawing.frame,
            shot: drawing.shot,
            camera: *camera,
        });
        let last = self.submitted.as_ref()?;
        (last.number + 1 == drawing.frame && last.shot == drawing.shot).then_some(last.camera)
    }

    /// The GPU got the frame that was recorded last.
    pub fn submit(&mut self) {
        self.submitted = self.recorded.take();
    }

    /// Whether a frame before `number` was recorded, and the GPU never got it.
    pub fn is_lost_before(&self, number: u64) -> bool {
        (self.recorded.as_ref()).is_some_and(|frame| frame.number != number)
    }

    /// The images of the last frame are gone.
    pub fn forget(&mut self) {
        self.submitted = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::camera::Camera3D;

    fn drawing(frame: u64) -> Drawing {
        Drawing {
            frame,
            ..Drawing::default()
        }
    }

    #[test]
    fn a_frame_goes_on_from_the_one_before_that_the_gpu_got() {
        let camera = Camera3D::new(320.0, 180.0).view();
        let mut last = LastFrame::default();
        let mut follows = |drawing: Drawing, submit: bool| {
            let lost = last.is_lost_before(drawing.frame);
            let follows = last.record(&drawing, &camera).is_some();
            assert_eq!(last.record(&drawing, &camera).is_some(), follows, "again");
            if submit {
                last.submit();
            }
            (follows, lost)
        };
        assert_eq!(follows(drawing(0), true), (false, false), "the first");
        assert_eq!(follows(drawing(1), true), (true, false));
        assert_eq!(follows(drawing(3), true), (false, false), "a gap");
        assert_eq!(follows(drawing(4), false), (true, false));
        assert_eq!(follows(drawing(5), true), (false, true), "4 was lost");
        assert_eq!(follows(drawing(6), true), (true, false));
        let mut cut = drawing(7);
        cut.shot.cut += 1;
        assert_eq!(follows(cut, true), (false, false), "another shot");
        cut.frame += 1;
        assert_eq!(follows(cut, true), (true, false));
        last.forget();
        cut.frame += 1;
        assert!(last.record(&cut, &camera).is_none(), "other images");
    }
}
