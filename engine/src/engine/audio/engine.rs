//! AudioEngine resource — wraps Kira's AudioManager with named sub-tracks.

use glam::{Quat, Vec3};
use kira::backend::Backend;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::track::{SpatialTrackHandle, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, DefaultBackend, Tween};
use std::time::Duration;

use super::components::AudioBus;
use crate::engine::math::axes::{rotation_to_y_up, to_y_up};

/// Kira's axes are those of glTF: X right, Y up, -Z forward. They are right-handed and
/// the game's left-handed, so every place has to be mirrored with the listener: a turn
/// of the listener alone swaps left and right, or front and back.
fn kira_position(position: Vec3) -> mint::Vector3<f32> {
    let [x, y, z] = to_y_up(position).to_array();
    mint::Vector3 { x, y, z }
}

fn kira_rotation(rotation: Quat) -> mint::Quaternion<f32> {
    let [x, y, z, s] = rotation_to_y_up(rotation).to_array();
    let v = mint::Vector3 { x, y, z };
    mint::Quaternion { v, s }
}

/// Moves a sound of [`AudioEngine::play_spatial`].
pub(super) fn move_sound(track: &mut SpatialTrackHandle, position: Vec3, tween: Tween) {
    track.set_position(kira_position(position), tween);
}

/// Resource wrapping the Kira audio backend.
///
/// Created once at startup. If creation fails the resource is simply not inserted
/// and `AudioSystem` early-returns.
pub struct AudioEngine<B: Backend = DefaultBackend> {
    manager: AudioManager<B>,
    music_track: TrackHandle,
    sfx_track: TrackHandle,
    ambient_track: TrackHandle,
    preview_track: TrackHandle,
    /// Currently playing preview handle (editor only)
    preview_handle: Option<StaticSoundHandle>,
    /// Kira listener handle (Phase 2)
    listener: Option<kira::listener::ListenerHandle>,
}

// Safety: Kira's AudioManager is Send but not Sync by default.
// We only ever access AudioEngine from the main thread through the System trait.
unsafe impl Sync for AudioEngine {}

impl AudioEngine {
    /// Try to create the audio engine. Returns `None` on failure (no-audio fallback).
    pub fn new() -> Option<Self> {
        match AudioManager::new(AudioManagerSettings::default()) {
            Ok(manager) => Self::with_manager(manager),
            Err(e) => {
                log::warn!("Failed to create audio engine: {e}. Running without audio.");
                None
            }
        }
    }
}

impl<B: Backend> AudioEngine<B> {
    fn with_manager(mut manager: AudioManager<B>) -> Option<Self> {
        let music_track = match manager.add_sub_track(TrackBuilder::default()) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("Failed to create music track: {e}");
                return None;
            }
        };
        let sfx_track = match manager.add_sub_track(TrackBuilder::default()) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("Failed to create sfx track: {e}");
                return None;
            }
        };
        let ambient_track = match manager.add_sub_track(TrackBuilder::default()) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("Failed to create ambient track: {e}");
                return None;
            }
        };
        let preview_track = match manager.add_sub_track(TrackBuilder::default()) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("Failed to create preview track: {e}");
                return None;
            }
        };

        log::info!("Audio engine initialized (Kira backend)");
        Some(Self {
            manager,
            music_track,
            sfx_track,
            ambient_track,
            preview_track,
            preview_handle: None,
            listener: None,
        })
    }

    /// Play a sound on the appropriate bus track. Returns the playback handle.
    pub fn play(
        &mut self,
        data: StaticSoundData,
        bus: AudioBus,
    ) -> Result<StaticSoundHandle, Box<dyn std::error::Error>> {
        let handle = match bus {
            AudioBus::Music => self.music_track.play(data)?,
            AudioBus::SFX => self.sfx_track.play(data)?,
            AudioBus::Ambient => self.ambient_track.play(data)?,
        };
        Ok(handle)
    }

    /// Play a spatial sound — creates a `SpatialTrackHandle` positioned in 3D.
    /// Requires a listener to be active.
    /// Returns both the sound handle and the spatial track handle (must be kept alive).
    pub fn play_spatial(
        &mut self,
        data: StaticSoundData,
        position: Vec3,
        max_distance: f32,
    ) -> Result<(StaticSoundHandle, SpatialTrackHandle), Box<dyn std::error::Error>> {
        let listener = self.listener.as_ref().ok_or("No audio listener active")?;

        let mut spatial_track = self.manager.add_spatial_sub_track(
            listener,
            kira_position(position),
            kira::track::SpatialTrackBuilder::new().distances(kira::track::SpatialTrackDistances {
                min_distance: 1.0,
                max_distance,
            }),
        )?;

        let handle = spatial_track.play(data)?;
        Ok((handle, spatial_track))
    }

    // ── Listener management (Phase 2) ──

    /// Create or update the Kira listener from entity position/rotation.
    pub fn update_listener(&mut self, position: Vec3, rotation: Quat) {
        let (pos, quat) = (kira_position(position), kira_rotation(rotation));

        let tween = Tween {
            duration: Duration::ZERO,
            ..Default::default()
        };

        match &mut self.listener {
            Some(handle) => {
                handle.set_position(pos, tween);
                handle.set_orientation(quat, tween);
            }
            None => match self.manager.add_listener(pos, quat) {
                Ok(handle) => {
                    self.listener = Some(handle);
                }
                Err(e) => {
                    log::warn!("Failed to create audio listener: {e}");
                }
            },
        }
    }

    /// Whether a listener currently exists.
    pub fn has_listener(&self) -> bool {
        self.listener.is_some()
    }

    // ── Bus volume controls ──

    /// Set the volume of a bus (in dB, instant).
    pub fn set_bus_volume(&mut self, bus: AudioBus, volume_db: f32) {
        let tween = Tween {
            duration: Duration::ZERO,
            ..Default::default()
        };
        let vol = kira::Decibels(volume_db);
        match bus {
            AudioBus::Music => self.music_track.set_volume(vol, tween),
            AudioBus::SFX => self.sfx_track.set_volume(vol, tween),
            AudioBus::Ambient => self.ambient_track.set_volume(vol, tween),
        }
    }

    /// Fade a bus to a target volume over a duration.
    pub fn fade_bus(&mut self, bus: AudioBus, target_db: f32, duration: Duration) {
        let tween = Tween {
            duration,
            ..Default::default()
        };
        let vol = kira::Decibels(target_db);
        match bus {
            AudioBus::Music => self.music_track.set_volume(vol, tween),
            AudioBus::SFX => self.sfx_track.set_volume(vol, tween),
            AudioBus::Ambient => self.ambient_track.set_volume(vol, tween),
        }
    }

    // ── Editor preview ──

    /// Play an audio clip on the dedicated preview track (editor).
    pub fn play_preview(
        &mut self,
        data: StaticSoundData,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // Stop any existing preview
        self.stop_preview();
        let handle = self.preview_track.play(data)?;
        self.preview_handle = Some(handle);
        Ok(())
    }

    /// Whether the preview runs, and the second that is heard. `None` once it is at its end.
    pub fn preview(&self) -> Option<(bool, f64)> {
        use kira::sound::PlaybackState as Is;
        let handle = self.preview_handle.as_ref()?;
        let runs = match handle.state() {
            Is::Stopped => return None,
            Is::Playing | Is::Resuming => true,
            _ => false,
        };
        Some((runs, handle.position()))
    }

    pub fn pause_preview(&mut self) {
        if let Some(handle) = &mut self.preview_handle {
            handle.pause(Tween::default());
        }
    }

    pub fn resume_preview(&mut self) {
        if let Some(handle) = &mut self.preview_handle {
            handle.resume(Tween::default());
        }
    }

    /// Goes to this second.
    pub fn seek_preview(&mut self, to: f64) {
        if let Some(handle) = &mut self.preview_handle {
            handle.seek_to(to);
        }
    }

    pub fn set_preview(&mut self, is_looped: bool, volume_db: f32) {
        if let Some(handle) = &mut self.preview_handle {
            handle.set_loop_region(is_looped.then(|| kira::sound::Region::from(0.0..)));
            handle.set_volume(volume_db, Tween::default());
        }
    }

    /// Stop the current preview.
    pub fn stop_preview(&mut self) {
        if let Some(ref mut handle) = self.preview_handle {
            handle.stop(Tween {
                duration: Duration::from_millis(50),
                ..Default::default()
            });
        }
        self.preview_handle = None;
    }

    /// Mutable access to the underlying Kira manager (for advanced use).
    pub fn manager_mut(&mut self) -> &mut AudioManager<B> {
        &mut self.manager
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::sync::{Arc, Mutex};

    use kira::backend::mock::MockBackend;
    use kira::effect::{Effect, EffectBuilder};
    use kira::info::Info;
    use kira::track::MainTrackBuilder;
    use kira::Frame;

    use super::*;

    /// Keeps the last frame of all that is played.
    #[derive(Clone)]
    struct Heard(Arc<Mutex<Frame>>);

    impl EffectBuilder for Heard {
        type Handle = ();
        fn build(self) -> (Box<dyn Effect>, ()) {
            (Box::new(self), ())
        }
    }

    impl Effect for Heard {
        fn process(&mut self, input: &mut [Frame], _dt: f64, _info: &Info) {
            *self.0.lock().expect("not poisoned") = *input.last().expect("a frame");
        }
    }

    /// What Kira gives the left and the right ear of a sound at `sound`.
    fn ears(listener: Vec3, rotation: Quat, sound: Vec3) -> (f32, f32) {
        let heard = Heard(Arc::new(Mutex::new(Frame::ZERO)));
        let manager = AudioManager::<MockBackend>::new(AudioManagerSettings {
            main_track_builder: MainTrackBuilder::new().with_effect(heard.clone()),
            ..Default::default()
        });
        let manager = manager.unwrap_or_else(|()| panic!("a manager"));
        let mut engine = AudioEngine::with_manager(manager).expect("an engine");
        engine.update_listener(listener, rotation);
        let one = StaticSoundData {
            sample_rate: 1,
            frames: vec![Frame::from_mono(1.0); 1000].into(),
            settings: Default::default(),
            slice: None,
        };
        let _playing = engine.play_spatial(one, sound, 100.0).expect("plays");
        let backend = engine.manager_mut().backend_mut();
        backend.on_start_processing();
        backend.process();
        let Frame { left, right } = *heard.0.lock().expect("not poisoned");
        assert!(left + right > 0.1, "silent: {left} {right}");
        (left, right)
    }

    #[test]
    fn a_sound_is_heard_on_the_side_it_is_on() {
        let turns = [
            Quat::IDENTITY,
            Quat::from_rotation_z(FRAC_PI_2),
            Quat::from_rotation_z(PI),
            Quat::from_rotation_y(0.9),
            Quat::from_euler(glam::EulerRot::ZYX, 2.1, -0.7, 0.4),
        ];
        for turn in turns {
            let at = Vec3::new(3.0, -7.0, 2.0);
            let ears = |direction: Vec3| ears(at, turn, at + turn * (direction * 5.0));

            let (left, right) = ears(Vec3::Y);
            assert!(right > 2.0 * left, "right, {turn}: {left} {right}");
            let (left, right) = ears(Vec3::NEG_Y);
            assert!(left > 2.0 * right, "left, {turn}: {left} {right}");

            let front = ears(Vec3::X);
            assert!((front.0 - front.1).abs() < 1e-3, "front, {turn}: {front:?}");
            let back = ears(Vec3::NEG_X);
            assert!((back.0 - back.1).abs() < 1e-3, "back, {turn}: {back:?}");
            // Kira's ears point a little to the front.
            assert!(front.0 > back.0, "{turn}: {front:?} {back:?}");

            // Above the head is no side either.
            let above = ears(Vec3::Z);
            assert!((above.0 - above.1).abs() < 1e-3, "above, {turn}: {above:?}");
        }
    }
}
