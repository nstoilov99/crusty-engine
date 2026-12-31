use super::*;
use crate::engine::rendering::rendering_3d::deferred::supersample::{jitter, SAMPLES};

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
        stage.supersample = Some(jitter);
        stage.draw(&camera, &things);
        let off = farthest(&stage.hdr(), &mean);
        assert!(off < 0.002 * brightest, "{off} of {brightest}");
    }

    stage.supersample = None;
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
        stage.supersample = supersampled.then_some(|_| Vec2::ZERO);
        stage.draw(&camera, &[]);
        let frame = stage.hdr();
        stage.supersample = None;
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

/// The last sample has the velocity of the only drawing of a usual frame, and after a cut none.
#[test]
fn all_samples_follow_the_same_frame() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let things = [Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(PLACE),
        palette: &[],
    }];
    let before = front().view();
    let mut aside = front();
    aside.look_at(PLACE + Vec3::new(-10.0, 0.5, 0.0), PLACE + Vec3::Y * 0.5);
    let aside = aside.view();
    let mut cut = aside;
    cut.shot.cut += 1;
    for (camera, follows) in [(aside, 1), (cut, 0)] {
        let [usual, sampled] = [None, Some((|_| Vec2::ZERO) as fn(u32) -> Vec2)].map(|samples| {
            stage.supersample = None;
            stage.draw(&before, &things);
            stage.supersample = samples;
            stage.draw(&camera, &things);
            let counters = stage.renderer.render_counters();
            assert_eq!(counters.has_last_frame, follows);
            stage.velocity()
        });
        assert_eq!(longest(&usual) > 1.0, follows == 1);
        assert_eq!(usual, sampled);
    }
}
