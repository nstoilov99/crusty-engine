//! What only the picture of the editor has of a scene: no file has it, and nothing undoes
//! it. The one place of the editor that writes to components without a command.

use hecs::{Entity, World};

use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::ecs::components::{EditorVisibility, Transform};
use crate::engine::ecs::hierarchy::mark_transform_dirty;
use crate::engine::physics::Collider;

use super::document::id_of;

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
#[derive(Debug, Clone, Copy)]
pub enum PictureChange {
    /// Whether the object, and what is under it, is shown.
    Visible(bool),
    ColliderLines(bool),
    SkeletonLines(bool),
    Playback(Playback),
    /// The one that is about more than the picture, for what the game made while it runs:
    /// without an id there is no edit of it, and no file. It moves nothing that has one.
    Moved(Transform),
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
            Self::Moved(_) if id_of(world, entity).is_some() => {}
            Self::Moved(to) => {
                if world.exchange_one::<Transform, _>(entity, to).is_ok() {
                    mark_transform_dirty(world, entity);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::{EntityGuid, TransformDirty};

    #[test]
    fn what_the_game_made_can_be_moved() {
        let mut world = World::new();
        let made = world.spawn((Transform::default(),));
        let to = Transform::new(glam::Vec3::X);
        PictureChange::Moved(to).make(&mut world, made);
        let now = world.get::<&Transform>(made).map(|it| it.position);
        assert_eq!(now.expect("there"), to.position);
        assert!(world.get::<&TransformDirty>(made).is_ok());

        let placed = world.spawn((Transform::default(), EntityGuid::new()));
        PictureChange::Moved(to).make(&mut world, placed);
        let still = world.get::<&Transform>(placed).map(|it| it.position);
        assert_eq!(still.expect("there"), glam::Vec3::ZERO);
    }
}
