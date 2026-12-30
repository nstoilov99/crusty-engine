//! What only the picture of the editor has of a scene: no file has it, and nothing undoes
//! it. The one place of the editor that writes to components without a command.

use hecs::{Entity, World};

use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::ecs::components::EditorVisibility;
use crate::engine::physics::Collider;

/// How an animation plays while the scene is edited.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playback {
    pub state: PlaybackState,
    pub time: f32,
    pub speed: f32,
    pub looping: bool,
}

impl Playback {
    pub fn of(player: &AnimationPlayer) -> Self {
        Self {
            state: player.state,
            time: player.time,
            speed: player.speed,
            looping: player.looping,
        }
    }
}

/// Panels ask for one, and the host makes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PictureChange {
    /// Whether the object, and what is under it, is shown.
    Visible(bool),
    ColliderLines(bool),
    SkeletonLines(bool),
    Playback(Playback),
}

impl PictureChange {
    // Not undone: see the top of the file.
    pub fn make(self, world: &mut World, entity: Entity) {
        match self {
            Self::Visible(visible) => {
                let _ = world.insert_one(entity, EditorVisibility { visible });
            }
            Self::ColliderLines(shown) => {
                if let Ok(mut collider) = world.get::<&mut Collider>(entity) {
                    collider.debug_draw_visible = shown;
                }
            }
            Self::SkeletonLines(shown) => {
                if let Ok(mut skeleton) = world.get::<&mut SkeletonInstance>(entity) {
                    skeleton.debug_draw_visible = shown;
                }
            }
            Self::Playback(playback) => {
                if let Ok(mut player) = world.get::<&mut AnimationPlayer>(entity) {
                    player.state = playback.state;
                    player.time = playback.time;
                    player.speed = playback.speed;
                    player.looping = playback.looping;
                }
            }
        }
    }
}
