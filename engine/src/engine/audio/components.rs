//! Audio ECS components — pure config, no Kira types.

use schema::Schema;

/// Which mixer bus an emitter routes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
pub enum AudioBus {
    Music,
    #[default]
    SFX,
    Ambient,
}

impl AudioBus {
    /// All bus variants for UI dropdowns.
    pub const ALL: &'static [AudioBus] = &[AudioBus::Music, AudioBus::SFX, AudioBus::Ambient];

    pub fn display_name(&self) -> &'static str {
        match self {
            AudioBus::Music => "Music",
            AudioBus::SFX => "SFX",
            AudioBus::Ambient => "Ambient",
        }
    }
}

/// Audio emitter component (pure config — no Kira handles).
///
/// Runtime playback state is tracked in `AudioSystem`'s internal map.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Audio")]
pub struct AudioEmitter {
    /// Content-relative path to audio clip (e.g. "audio/music.ogg")
    #[schema(asset = "audio")]
    pub clip_path: String,
    /// Which mixer bus to route through
    pub bus: AudioBus,
    /// Volume in dB (0.0 = unity, negative = quieter)
    #[schema(range(-80.0..=12.0), unit = "dB")]
    pub volume_db: f32,
    /// Playback rate multiplier (1.0 = normal)
    #[schema(range(0.1..=4.0))]
    pub pitch: f32,
    /// Whether the clip loops
    pub looping: bool,
    /// Auto-play when the emitter is spawned / enters play mode
    pub auto_play: bool,
    /// Spatial (3D) audio — position comes from the entity's Transform
    pub spatial: bool,
    /// Max audible distance for spatial emitters (metres)
    #[schema(range(1.0..=1000.0), unit = "m")]
    pub max_distance: f32,
    /// Hide range wireframe during play mode (visible in edit mode regardless)
    pub hide_range_in_game: bool,
}

impl Default for AudioEmitter {
    fn default() -> Self {
        Self {
            clip_path: String::new(),
            bus: AudioBus::default(),
            volume_db: 0.0,
            pitch: 1.0,
            looping: false,
            auto_play: false,
            spatial: false,
            max_distance: 50.0,
            hide_range_in_game: true,
        }
    }
}

/// Audio listener component — marks the entity whose Transform drives the
/// spatial audio listener position/orientation.
///
/// Only the first active listener found is used; extras log a warning.
#[derive(Debug, Clone, Copy, Schema)]
#[schema(group = "Audio")]
pub struct AudioListener {
    /// Whether this listener is active
    pub active: bool,
}

impl Default for AudioListener {
    fn default() -> Self {
        Self { active: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_emitter_defaults() {
        let e = AudioEmitter::default();
        assert!(e.clip_path.is_empty());
        assert_eq!(e.bus, AudioBus::SFX);
        assert_eq!(e.volume_db, 0.0);
        assert_eq!(e.pitch, 1.0);
        assert!(!e.looping);
        assert!(!e.auto_play);
        assert!(!e.spatial);
        assert_eq!(e.max_distance, 50.0);
    }

    #[test]
    fn audio_listener_defaults() {
        let l = AudioListener::default();
        assert!(l.active);
    }

    #[test]
    fn audio_bus_display_names() {
        assert_eq!(AudioBus::Music.display_name(), "Music");
        assert_eq!(AudioBus::SFX.display_name(), "SFX");
        assert_eq!(AudioBus::Ambient.display_name(), "Ambient");
    }

    #[test]
    fn audio_bus_all_contains_all_variants() {
        assert_eq!(AudioBus::ALL.len(), 3);
        assert!(AudioBus::ALL.contains(&AudioBus::Music));
        assert!(AudioBus::ALL.contains(&AudioBus::SFX));
        assert!(AudioBus::ALL.contains(&AudioBus::Ambient));
    }

    #[test]
    fn audio_emitter_clone_preserves_all_fields() {
        let original = AudioEmitter {
            clip_path: "music.ogg".to_string(),
            bus: AudioBus::Ambient,
            volume_db: -12.0,
            pitch: 0.5,
            looping: true,
            auto_play: true,
            spatial: true,
            max_distance: 200.0,
            hide_range_in_game: false,
        };
        let cloned = original.clone();
        assert_eq!(cloned.clip_path, original.clip_path);
        assert_eq!(cloned.bus, original.bus);
        assert_eq!(cloned.volume_db, original.volume_db);
        assert_eq!(cloned.pitch, original.pitch);
        assert_eq!(cloned.looping, original.looping);
        assert_eq!(cloned.auto_play, original.auto_play);
        assert_eq!(cloned.spatial, original.spatial);
        assert_eq!(cloned.max_distance, original.max_distance);
    }
}
