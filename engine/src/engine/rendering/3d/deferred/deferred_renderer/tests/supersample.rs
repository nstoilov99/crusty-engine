use super::*;
use crate::engine::rendering::rendering_3d::deferred::supersample::{jitter, SAMPLES};

/// Draws one frame as the render thread does: `camera` with each sample's jitter.
fn draw_all(stage: &mut Stage, camera: CameraView, things: &[Thing], of: fn(u32) -> Vec2) {
    let frame = stage.frame;
    for sample in 0..SAMPLES {
        stage.sample = Some(sample);
        stage.frame = frame;
        let jitter = of(sample);
        stage.draw(&CameraView { jitter, ..camera }, things);
    }
    stage.sample = None;
}

fn farthest(a: &[Vec3], b: &[Vec3]) -> f32 {
    let apart = a.iter().zip(b).map(|(a, b)| (*a - *b).abs().max_element());
    apart.fold(0.0, f32::max)
}

#[test]
fn the_places_fill_the_pixel_evenly() {
    let places: Vec<Vec2> = (0..SAMPLES).map(jitter).collect();
    assert_eq!(places[0], Vec2::splat(-0.375));
    assert_eq!(places[1], Vec2::new(-0.125, -0.375));
    assert_eq!(places[15], Vec2::splat(0.375));
    assert_eq!(places.iter().sum::<Vec2>(), Vec2::ZERO);
}

#[test]
fn a_supersampled_frame_is_the_mean_of_its_samples() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_dir = Vec3::new(0.6, -0.4, -1.0).normalize().into();
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let things = [Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(PLACE) * Mat4::from_rotation_z(0.5),
        palette: &[],
    }];
    let camera = front().view();
    let mut mean = vec![Vec3::ZERO; (SIZE[0] * SIZE[1]) as usize];
    for sample in 0..SAMPLES {
        let jitter = jitter(sample);
        stage.draw(&CameraView { jitter, ..camera }, &things);
        for (mean, light) in mean.iter_mut().zip(stage.hdr()) {
            *mean += light / SAMPLES as f32;
        }
    }
    stage.draw(&camera, &things);
    let one = stage.hdr();
    let brightest = one.iter().map(|light| light.max_element());
    let brightest = brightest.fold(0.0, f32::max);
    assert!(farthest(&one, &mean) > 0.2 * brightest, "smooth edges");

    // Twice, because the second one must not go on from the sum of the first.
    for _ in 0..2 {
        draw_all(&mut stage, camera, &things, jitter);
        let off = farthest(&stage.hdr(), &mean);
        assert!(off < 0.002 * brightest, "{off} of {brightest}");
    }

    stage.draw(&camera, &things);
    assert_eq!(stage.hdr(), one, "the next frame is a usual one");
}

#[test]
fn particles_move_once_in_a_supersampled_frame() {
    let drawn = |supersampled: bool| {
        let mut stage = Stage::new()?;
        stage.emitters = vec![super::particles::emitter(PLACE)];
        let camera = front().view();
        for _ in 0..20 {
            stage.draw(&camera, &[]);
        }
        match supersampled {
            true => draw_all(&mut stage, camera, &[], |_| Vec2::ZERO),
            false => stage.draw(&camera, &[]),
        }
        let frame = stage.hdr();
        stage.draw(&camera, &[]);
        Some([frame, stage.hdr()])
    };
    let (Some(once), Some(many)) = (drawn(false), drawn(true)) else {
        return;
    };
    assert!(farthest(&once[0], &once[1]) > 0.01, "they move");
    for (once, many) in once.iter().zip(&many) {
        let off = farthest(once, many);
        assert!(off < 0.002, "{off}");
    }
}
