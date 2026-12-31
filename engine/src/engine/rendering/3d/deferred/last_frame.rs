//! Whether a frame goes on from the last one.

use crate::engine::camera::{CameraView, Shot};
use glam::Vec2;

/// One drawing of a frame's scene.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawing {
    /// Moves the picture by so many render pixels, right and down. Zero is off.
    pub jitter: Vec2,
    /// This is one of the [`SAMPLES`](super::supersample::SAMPLES) drawings of the frame, in
    /// order. The last one leaves the whole frame in the target. The GPU must have finished
    /// one before the next is recorded: they share the frame's slot.
    pub sample: Option<u32>,
}

/// Decides once for each frame whether it goes on from the last one, for all that is kept
/// from one to the next.
#[derive(Default)]
pub struct LastFrame {
    number: u64,
    shot: Shot,
    /// Of the last frame, if this one goes on from it.
    camera: Option<CameraView>,
    /// Of this frame, once it is recorded and until the GPU gets it.
    recorded: Option<CameraView>,
    submitted: Option<(u64, Shot, CameraView)>,
}

impl LastFrame {
    /// The next frame. It goes on from the last one if that was the one before, the GPU got
    /// it and it is of the same shot, and if the places of its instances are still there.
    /// Returns whether a frame was recorded that the GPU did not get.
    pub fn begin(&mut self, number: u64, shot: Shot, has_last_places: bool) -> bool {
        let follows = |(last, last_shot, _): &(u64, Shot, CameraView)| {
            has_last_places && last.checked_add(1) == Some(number) && *last_shot == shot
        };
        let last = self.submitted.take().filter(follows);
        self.camera = last.map(|(.., camera)| camera);
        (self.number, self.shot) = (number, shot);
        self.recorded.take().is_some()
    }

    pub fn camera(&self) -> Option<&CameraView> {
        self.camera.as_ref()
    }

    pub fn record(&mut self, camera: &CameraView) {
        self.recorded = Some(*camera);
    }

    /// The GPU got what was recorded last.
    pub fn submit(&mut self) {
        let recorded = self.recorded.take();
        self.submitted = recorded.map(|camera| (self.number, self.shot, camera));
    }

    /// The images of the last frame are gone.
    pub fn forget(&mut self) {
        self.camera = None;
        self.submitted = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::camera::Camera3D;

    #[test]
    fn a_frame_goes_on_from_the_one_before_that_the_gpu_got() {
        let camera = Camera3D::new(320.0, 180.0).view();
        let mut last = LastFrame::default();
        let mut frame = |number: u64, cut: u64, submit: bool| {
            let shot = Shot { cut, camera: None };
            let lost = last.begin(number, shot, true);
            // Each sample is recorded, and all follow the same frame.
            let follows = [(); 2].map(|()| {
                last.record(&camera);
                last.camera().is_some()
            });
            assert_eq!(follows[0], follows[1]);
            if submit {
                last.submit();
            }
            (follows[0], lost)
        };
        assert_eq!(frame(0, 0, true), (false, false), "the first");
        assert_eq!(frame(1, 0, true), (true, false));
        assert_eq!(frame(3, 0, true), (false, false), "a gap");
        assert_eq!(frame(4, 0, false), (true, false));
        assert_eq!(frame(5, 0, true), (false, true), "4 was lost");
        assert_eq!(frame(6, 0, false), (true, false));
        assert_eq!(frame(6, 0, true), (false, true), "once more");
        assert_eq!(frame(7, 1, true), (false, false), "another shot");
        assert_eq!(frame(8, 1, true), (true, false));
    }

    #[test]
    fn what_is_gone_has_no_last_frame() {
        let camera = Camera3D::new(320.0, 180.0).view();
        let shot = Shot::default();
        let drawn = |last: &mut LastFrame, number| {
            last.begin(number, shot, true);
            last.record(&camera);
            last.submit();
        };
        let mut last = LastFrame::default();
        drawn(&mut last, 0);
        // A frame that is not drawn, though the next one has the number after 0.
        last.begin(0, shot, true);
        last.begin(1, shot, true);
        assert!(last.camera().is_none(), "another was between them");

        drawn(&mut last, 1);
        last.begin(2, shot, false);
        assert!(last.camera().is_none(), "no places of the instances");

        drawn(&mut last, 2);
        last.begin(3, shot, true);
        assert!(last.camera().is_some());
        last.forget();
        assert!(last.camera().is_none(), "other images");
    }
}
