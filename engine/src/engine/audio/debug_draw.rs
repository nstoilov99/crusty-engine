//! The range of the sounds that show it while the game runs: an orange cross and a sphere.
//! While a scene is edited, the viewport shows that of the selected sound instead
//! (`editor::viewport::reach_of`).

use crate::engine::audio::components::AudioEmitter;
use crate::engine::debug_draw::DebugDrawBuffer;
use crate::engine::ecs::components::Transform;

/// Orange color for audio debug visualization.
const AUDIO_COLOR: [f32; 4] = [1.0, 0.55, 0.2, 1.0];

/// For a game that runs: each spatial [`AudioEmitter`] that does not hide its range there.
pub fn submit_audio_debug_draws(world: &hecs::World, buffer: &mut DebugDrawBuffer) {
    for (_entity, (transform, emitter)) in world.query::<(&Transform, &AudioEmitter)>().iter() {
        if !emitter.spatial || emitter.clip_path.is_empty() || emitter.hide_range_in_game {
            continue;
        }

        let pos = [
            transform.position.x,
            transform.position.y,
            transform.position.z,
        ];

        // Orange cross at emitter position
        let s = 0.3;
        buffer.line(
            [pos[0] - s, pos[1], pos[2]],
            [pos[0] + s, pos[1], pos[2]],
            AUDIO_COLOR,
        );
        buffer.line(
            [pos[0], pos[1] - s, pos[2]],
            [pos[0], pos[1] + s, pos[2]],
            AUDIO_COLOR,
        );
        buffer.line(
            [pos[0], pos[1], pos[2] - s],
            [pos[0], pos[1], pos[2] + s],
            AUDIO_COLOR,
        );

        // Wireframe sphere showing max_distance
        buffer.sphere_wireframe(pos, emitter.max_distance, AUDIO_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_game_shows_only_the_ranges_that_ask_for_it() {
        let drawn = |spatial: bool, hide_range_in_game: bool| {
            let mut world = hecs::World::new();
            let sound = AudioEmitter {
                clip_path: "hit.ogg".into(),
                spatial,
                hide_range_in_game,
                ..AudioEmitter::default()
            };
            world.spawn((Transform::default(), sound));
            let mut lines = DebugDrawBuffer::new();
            submit_audio_debug_draws(&world, &mut lines);
            !lines.drain().0.is_empty()
        };
        assert!(drawn(true, false));
        assert!(!drawn(true, true));
        assert!(!drawn(false, false));
    }
}
