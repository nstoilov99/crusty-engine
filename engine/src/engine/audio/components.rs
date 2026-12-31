//! Audio ECS components — pure config, no Kira types.

use schema::Schema;

/// Which mixer bus an emitter routes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
pub enum AudioBus {
    /// Follows the music volume.
    Music,
    /// Follows the effects volume.
    #[default]
    SFX,
    /// Follows the ambience volume.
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

/// Plays a sound.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Audio")]
pub struct AudioEmitter {
    /// The sound file.
    #[schema(asset = "audio")]
    pub clip_path: String,
    /// Which volume setting controls it. Spatial sounds follow only the main volume.
    pub bus: AudioBus,
    /// Loudness. 0 plays the file as it is, below 0 is quieter.
    #[schema(range(-80.0..=12.0), unit = "dB")]
    pub volume_db: f32,
    /// Playback speed, which also changes the pitch. 1 plays the file as it is.
    #[schema(range(0.1..=4.0))]
    pub pitch: f32,
    /// Starts over when it ends.
    pub looping: bool,
    /// Plays as soon as the game starts. Turn off if a script starts it.
    pub auto_play: bool,
    /// Heard from the object's position, and quieter from far away. Does not work on a
    /// child object: the parent's position is ignored.
    pub spatial: bool,
    /// Silent beyond this distance.
    #[schema(range(1.0..=1000.0), unit = "m")]
    pub max_distance: f32,
    /// Hides the lines that show its range while the game runs.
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

/// The ears of the game: spatial sounds are heard from here. A scene uses the first one
/// that is active, or the camera if there is none. Does not work on a child object.
#[derive(Debug, Clone, Copy, Schema)]
#[schema(group = "Audio")]
pub struct AudioListener {
    /// Turn off to stop listening from here.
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
