use crate::engine::ecs::access::SystemDescriptor;
use crate::engine::ecs::commands::CommandBuffer;
use crate::engine::ecs::components::{DirectionalLight, Sky};
use crate::engine::ecs::resources::{EditorState, Resources, Time};
use crate::engine::ecs::schedule::{Stage, System};
use crate::engine::ecs::system_names;

/// The sun: the one directional light the renderer lights with and casts
/// shadows from. The first one the world has; `None` without any.
pub fn sun(world: &hecs::World) -> Option<DirectionalLight> {
    world
        .query::<&DirectionalLight>()
        .iter()
        .next()
        .map(|(_, light)| *light)
}

/// The sky the scene has: the first one, `None` without any.
pub fn sky(world: &hecs::World) -> Option<Sky> {
    world.query::<&Sky>().iter().next().map(|(_, sky)| *sky)
}

/// Moves the hour of every [`Sky`] on, with the game's time.
#[derive(Default)]
pub struct SkyClockSystem {
    /// Hours that were too short for the component's number, which has 24 bits.
    left_over: f64,
}

impl SkyClockSystem {
    pub fn stage() -> Stage {
        Stage::PreUpdate
    }

    pub fn descriptor() -> SystemDescriptor {
        SystemDescriptor::new(system_names::SKY_CLOCK)
            .reads_resource::<Time>()
            .reads_resource::<EditorState>()
            .writes::<Sky>()
    }
}

impl System for SkyClockSystem {
    fn run(&mut self, world: &hecs::World, resources: &mut Resources, _: &mut CommandBuffer) {
        let seconds = f64::from(Time::playing_delta(resources));
        // The scene has one. A second is not read, and may stand still.
        let mut skies = world.query::<&mut Sky>();
        let Some((_, sky)) = skies.iter().next() else {
            return;
        };
        if seconds > 0.0 && sky.day_minutes > 0.0 && sky.hour.is_finite() {
            let from = f64::from(sky.hour);
            let to = from + seconds * 24.0 / (f64::from(sky.day_minutes) * 60.0) + self.left_over;
            sky.hour = to as f32;
            self.left_over = to - f64::from(sky.hour);
            if sky.hour >= 24.0 {
                sky.hour = sky.hour.rem_euclid(24.0);
            }
        }
    }

    fn name(&self) -> &str {
        system_names::SKY_CLOCK
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::resources::PlayMode;

    /// The hour after `frames` of `dt` seconds, from `sky`.
    fn hour_after(sky: Sky, frames: usize, dt: f32, resources: &mut Resources) -> f32 {
        let mut world = hecs::World::new();
        let entity = world.spawn((sky,));
        let mut clock = SkyClockSystem::default();
        for _ in 0..frames {
            if let Some(time) = resources.get_mut::<Time>() {
                time.advance(dt);
            }
            clock.run(&world, resources, &mut CommandBuffer::new());
        }
        let hour = world.get::<&Sky>(entity).expect("a sky").hour;
        hour
    }

    #[test]
    fn a_day_passes_in_its_minutes_and_starts_again() {
        let mut resources = Resources::new();
        resources.insert(Time::new());
        let sky = |hour, day_minutes| Sky {
            hour,
            day_minutes,
            ..Sky::default()
        };
        // Half a day, in a minute of 60 frames a second.
        let hour = hour_after(sky(18.0, 2.0), 3600, 1.0 / 60.0, &mut resources);
        assert!((hour - 6.0).abs() < 1e-3, "{hour}");
        // A day as long as a real one, at 1000 frames a second for ten seconds: a
        // frame is less than what the hour's number can tell apart.
        let hour = hour_after(sky(18.0, 1440.0), 10_000, 1e-3, &mut resources);
        assert!((hour - 18.0 - 10.0 / 3600.0).abs() < 4e-6, "{hour}");
        assert_eq!(hour_after(sky(18.0, 0.0), 100, 1.0, &mut resources), 18.0);
    }

    #[test]
    fn the_hour_stands_still_in_edit_mode_and_in_a_pause() {
        let sky = Sky {
            day_minutes: 1.0,
            ..Sky::default()
        };
        let mut resources = Resources::new();
        resources.insert(Time::new());
        resources.insert(EditorState::new());
        assert_eq!(hour_after(sky, 60, 0.1, &mut resources), sky.hour);
        resources.get_mut::<EditorState>().unwrap().play_mode = PlayMode::Playing;
        assert!(hour_after(sky, 60, 0.1, &mut resources) > sky.hour);
        resources.get_mut::<Time>().unwrap().paused = true;
        assert_eq!(hour_after(sky, 60, 0.1, &mut resources), sky.hour);
    }

    #[test]
    fn the_first_directional_light_is_the_sun() {
        let mut world = hecs::World::new();
        assert!(sun(&world).is_none());
        world.spawn((DirectionalLight {
            shadow_enabled: true,
            ..DirectionalLight::default()
        },));
        world.spawn((DirectionalLight::default(),));
        assert!(sun(&world).is_some_and(|sun| sun.shadow_enabled));
    }
}
