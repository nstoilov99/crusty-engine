//! What a particle does in the world and how it looks, by the light it adds to the picture.

use super::sky::drawn;
use super::{Stage, SIZE};
use crate::engine::camera::{world_to_screen, Camera3D};
use crate::engine::ecs::components::Sky;
use crate::engine::rendering::frame_packet::{
    EmissionParameters, EmitterFlags, ForceParameters, PlanktonEmitterFrameData, VisualParameters,
};
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky};
use glam::{Mat4, Vec2, Vec3};
use std::sync::Arc;

const COLOR: Vec3 = Vec3::new(1.0, 0.5, 0.25);
/// 10 m before the emitter's place.
const EYE: Vec3 = Vec3::new(3000.0, -2000.0, 50.0);
const PLACE: Vec3 = Vec3::new(3010.0, -2000.0, 50.0);

/// One particle that stays where it is, emitted in the first frame.
pub(super) fn emitter(at: Vec3) -> PlanktonEmitterFrameData {
    PlanktonEmitterFrameData {
        entity_guid: uuid::Uuid::from_u128(1),
        world_transform: Mat4::from_translation(at).to_cols_array_2d(),
        emission: EmissionParameters {
            shape_type: 0,
            shape_params: [0.0; 4],
            emission_rate: 1.0,
            burst_count: 0,
            burst_interval: 0.0,
            velocity_base: [0.0; 3],
            velocity_variance: 0.0,
            lifetime_min: 1000.0,
            lifetime_max: 1000.0,
        },
        forces: ForceParameters {
            gravity: [0.0; 3],
            drag: 0.0,
            wind: [0.0; 3],
            turbulence_strength: 0.0,
            turbulence_scale: 1.0,
            turbulence_speed: 0.0,
        },
        visual: VisualParameters {
            size_start: 1.0,
            size_end: 1.0,
            color_start: COLOR.extend(1.0).into(),
            color_end: COLOR.extend(1.0).into(),
            texture_path: String::new(),
            soft_fade_distance: 0.0,
            lit: false,
        },
        flags: EmitterFlags { blend_mode: 0 },
        delta_time: 1.0,
        capacity: 256,
    }
}

fn eye() -> Camera3D {
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    camera.look_at(EYE, PLACE);
    camera
}

/// The light of the pixel that shows a point of the world.
fn light_at(stage: &Stage, point: Vec3) -> Vec3 {
    let size = Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
    let at = world_to_screen(&eye().view(), point, [0.0, 0.0, size.x, size.y]).expect("in view");
    stage.hdr()[at[1] as usize * SIZE[0] as usize + at[0] as usize]
}

#[test]
fn what_is_in_the_air_stays_there_when_the_emitter_moves() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let aside = PLACE + Vec3::Y * 3.0;
    stage.emitters = vec![emitter(PLACE)];
    stage.draw(&eye().view(), &[]);
    assert_eq!(light_at(&stage, PLACE), COLOR);
    assert_eq!(light_at(&stage, aside), Vec3::ZERO);

    // Another second, so another particle, and that one is where the emitter is now.
    stage.emitters = vec![emitter(aside)];
    stage.draw(&eye().view(), &[]);
    assert_eq!(light_at(&stage, PLACE), COLOR);
    assert_eq!(light_at(&stage, aside), COLOR);
}

#[test]
fn an_emitter_that_comes_back_elsewhere_finds_its_particles_where_they_were() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let aside = PLACE + Vec3::Y * 3.0;
    stage.emitters = vec![emitter(PLACE)];
    stage.draw(&eye().view(), &[]);
    stage.emitters.clear();
    stage.draw(&eye().view(), &[]);
    // It comes back while time stands still, so there is no second particle.
    let mut back = emitter(aside);
    back.delta_time = 0.0;
    stage.emitters = vec![back];
    stage.draw(&eye().view(), &[]);
    assert_eq!(light_at(&stage, PLACE), COLOR);
    assert_eq!(light_at(&stage, aside), Vec3::ZERO);
}

/// Without an emitter in the frame, too: nothing is left of the last one.
#[test]
fn a_frame_without_emitters_has_no_particles() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.emitters = vec![emitter(PLACE)];
    stage.draw(&eye().view(), &[]);
    stage.emitters.clear();
    stage.draw(&eye().view(), &[]);
    assert_eq!(light_at(&stage, PLACE), Vec3::ZERO);
}

#[test]
fn fog_takes_the_light_of_a_particle_as_that_of_a_surface() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    // 100 by the kilometre is 1/e on 10 m.
    let sky = Sky {
        fog: 100.0,
        fog_base: 1000.0,
        ..Sky::default()
    };
    let air = Arc::new(Atmosphere::new(&sky));
    stage.sky = Some(DrawnSky::new(air, &sky, Vec3::ONE));
    stage.draw(&eye().view(), &[]);
    let without = light_at(&stage, PLACE);
    stage.emitters = vec![emitter(PLACE)];
    stage.draw(&eye().view(), &[]);
    let added = light_at(&stage, PLACE) - without;
    let expected = COLOR * (-1.0f32).exp();
    assert!(added.abs_diff_eq(expected, 0.003), "{added} for {expected}");
}

#[test]
fn a_lit_particle_has_the_colour_of_the_sun_and_the_sky() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_color = [1.0, 0.5, 0.0];
    stage.light.directional_light_intensity = std::f32::consts::PI;
    stage.light.ambient_above = [0.0, 0.0, 1.0];
    stage.light.ambient_below = [0.5, 0.0, 0.0];
    let mut lit = emitter(PLACE);
    lit.visual.lit = true;
    stage.emitters = vec![lit];
    stage.draw(&eye().view(), &[]);
    let (is, expected) = (light_at(&stage, PLACE), COLOR * Vec3::new(1.25, 0.5, 0.5));
    assert!(is.abs_diff_eq(expected, 0.002), "{is} for {expected}");
}

/// And not of the two colors.
#[test]
fn a_lit_particle_under_a_sky_has_its_mean_color() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_intensity = 0.0;
    stage.light.ambient_above = [1.0; 3];
    let sky = drawn(Sky::default(), Vec3::ONE);
    let all = sky.light.all;
    stage.sky = Some(sky);
    stage.draw(&eye().view(), &[]);
    let without = light_at(&stage, PLACE);
    let mut lit = emitter(PLACE);
    lit.visual.lit = true;
    stage.emitters = vec![lit];
    stage.draw(&eye().view(), &[]);
    let (is, expected) = (light_at(&stage, PLACE) - without, COLOR * all);
    assert!(is.abs_diff_eq(expected, 0.002), "{is} for {expected}");
}
