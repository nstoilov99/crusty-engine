use crate::engine::ecs::access::SystemDescriptor;
use crate::engine::ecs::commands::CommandBuffer;
use crate::engine::ecs::components::{DirectionalLight, Sky};
use crate::engine::ecs::resources::{EditorState, Resources, Time};
use crate::engine::ecs::schedule::{Stage, System};
use crate::engine::ecs::system_names;
use glam::Vec3;
use std::f32::consts::TAU;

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
    let entity = sky_entity(world)?;
    world.get::<&Sky>(entity).ok().map(|sky| *sky)
}

pub fn sky_entity(world: &hecs::World) -> Option<hecs::Entity> {
    world
        .query::<&Sky>()
        .iter()
        .next()
        .map(|(entity, _)| entity)
}

/// The most air, and the most haze, that a sky has.
pub const SKY_MAX_AMOUNT: f32 = 5.0;

/// A sky with the numbers that it is drawn with, whatever a scene file says.
pub fn checked_sky(sky: &Sky) -> Sky {
    let known = |value: f32, or: f32| if value.is_finite() { value } else { or };
    let amount = |value: f32| match value.is_nan() {
        true => 0.0,
        false => value.clamp(0.0, SKY_MAX_AMOUNT),
    };
    Sky {
        hour: match known(sky.hour, 12.0) {
            hour if (0.0..=24.0).contains(&hour) => hour,
            hour => hour.rem_euclid(24.0),
        },
        day_minutes: known(sky.day_minutes, 0.0).max(0.0),
        tilt: known(sky.tilt, 0.0).clamp(-90.0, 90.0),
        air: amount(sky.air),
        haze: amount(sky.haze),
    }
}

/// Where the sun is at a sky's hour, and what it goes around. It rises at 6 on the
/// right (+Y), is highest at 12, `tilt` degrees from straight up towards -X, and sets
/// at 18.
pub fn sun_place(sky: &Sky) -> (Vec3, Vec3) {
    let sky = checked_sky(sky);
    let (west, high) = ((sky.hour - 12.0) / 24.0 * TAU).sin_cos();
    let (lean, up) = sky.tilt.to_radians().sin_cos();
    // At 90 degrees it is a little less than nothing, and the sun would shine at night.
    let up = up.max(0.0);
    let noon = Vec3::new(-lean, 0.0, up);
    let to_sun = noon * high + Vec3::NEG_Y * west;
    (to_sun.normalize(), Vec3::new(up, 0.0, lean))
}

/// Whether the sun can cast a shadow: by its own switch, and by the hour if the scene
/// has a sky.
pub fn sun_casts_shadows(world: &hecs::World) -> bool {
    sun(world).is_some_and(|sun| sun.shadow_enabled)
        && sky(world).is_none_or(|sky| sun_place(&sky).0.z > 0.0)
}

/// What [`SkyClockSystem`] keeps from frame to frame.
#[derive(Default)]
struct SkyClock {
    /// The hour that it set last, and what was too short for that number, which has 24
    /// bits.
    hour: f32,
    left_over: f64,
}

/// Moves the hour of the scene's [`Sky`] on, with the game's time.
pub struct SkyClockSystem;

impl SkyClockSystem {
    pub fn stage() -> Stage {
        Stage::PreUpdate
    }

    pub fn descriptor() -> SystemDescriptor {
        SystemDescriptor::new(system_names::SKY_CLOCK)
            .reads_resource::<Time>()
            .reads_resource::<EditorState>()
            .writes_resource::<SkyClock>()
            .writes::<Sky>()
    }
}

impl System for SkyClockSystem {
    fn run(&mut self, world: &hecs::World, resources: &mut Resources, _: &mut CommandBuffer) {
        let seconds = f64::from(Time::playing_delta(resources));
        let Some(entity) = sky_entity(world) else {
            return;
        };
        let Ok(mut sky) = world.get::<&mut Sky>(entity) else {
            return;
        };
        let now = checked_sky(&sky);
        if seconds <= 0.0 || now.day_minutes <= 0.0 {
            return;
        }
        let last = resources.remove::<SkyClock>().unwrap_or_default();
        // Nothing, if something else has set the hour: Stop, a script, another scene.
        let left_over = if last.hour == now.hour {
            last.left_over
        } else {
            0.0
        };
        let passed = seconds * 24.0 / (f64::from(now.day_minutes) * 60.0);
        let to = (f64::from(now.hour) + left_over + passed).rem_euclid(24.0);
        sky.hour = to as f32;
        resources.insert(SkyClock {
            hour: sky.hour,
            left_over: to - f64::from(sky.hour),
        });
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
        let mut clock = SkyClockSystem;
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
        // Many days in a frame, and an hour that is none.
        let hour = hour_after(sky(17.0, 1e-10), 1, 1.0 / 60.0, &mut resources);
        let days = f64::from(1.0f32 / 60.0) / (f64::from(1e-10f32) * 60.0);
        assert!((f64::from(hour) - (17.0 + days * 24.0) % 24.0).abs() < 1e-3);
        for (hour, minutes) in [(17.0, 1e-42), (-30.0, 1.0), (1e30, 1.0)] {
            let hour = hour_after(sky(hour, minutes), 3, 1.0 / 60.0, &mut resources);
            assert!((0.0..=24.0).contains(&hour), "{hour}");
        }
    }

    /// Of a clock that ran before, as after Stop and Play.
    #[test]
    fn the_same_hour_goes_on_the_same_way() {
        let sky = Sky {
            hour: 17.0,
            day_minutes: 1.0,
            ..Sky::default()
        };
        let mut resources = Resources::new();
        resources.insert(Time::new());
        let mut world = hecs::World::new();
        let entity = world.spawn((sky,));
        let mut clock = SkyClockSystem;
        let runs = [(); 3].map(|()| {
            *world.get::<&mut Sky>(entity).expect("a sky") = sky;
            [(); 5].map(|()| {
                if let Some(time) = resources.get_mut::<Time>() {
                    time.advance(1.0 / 60.0);
                }
                clock.run(&world, &mut resources, &mut CommandBuffer::new());
                world.get::<&Sky>(entity).expect("a sky").hour
            })
        });
        assert_eq!(runs[0], runs[1]);
        assert_eq!(runs[0], runs[2]);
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
        assert!(sun_casts_shadows(&world));
        let sky = world.spawn((Sky::default(),));
        assert!(sun_casts_shadows(&world));
        world.get::<&mut Sky>(sky).expect("a sky").hour = 20.0;
        assert!(!sun_casts_shadows(&world));
    }
}
