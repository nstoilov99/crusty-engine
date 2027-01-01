//! What anti-aliasing does to the picture, and what it must not leave in it.

use super::*;
use crate::engine::ecs::components::Sky;
use crate::engine::rendering::rendering_3d::deferred::supersample::jitter;
use crate::engine::rendering::rendering_3d::Atmosphere;

/// Of the light's brightness, over all pixels.
fn off(a: &[Vec3], b: &[Vec3]) -> f32 {
    let sum = |lights: &mut dyn Iterator<Item = Vec3>| lights.map(|l| l.element_sum()).sum::<f32>();
    let apart = sum(&mut a.iter().zip(b).map(|(a, b)| (*a - *b).abs()));
    apart / sum(&mut b.iter().copied())
}

fn farthest(a: &[Vec3], b: &[Vec3]) -> f32 {
    let apart = a.iter().zip(b).map(|(a, b)| (*a - *b).abs().max_element());
    apart.fold(0.0, f32::max)
}

/// How many pixels can be told apart.
fn unlike(a: &[Vec3], b: &[Vec3]) -> usize {
    let apart = a.iter().zip(b).map(|(a, b)| (*a - *b).abs().max_element());
    apart.filter(|&off| off > 0.02).count()
}

/// As a linear filter makes a picture larger.
fn enlarged(light: &[Vec3], from: [u32; 2], to: [u32; 2]) -> Vec<Vec3> {
    let texel = |x: f32, y: f32| {
        let [x, y] =
            [(x, from[0]), (y, from[1])].map(|(at, side)| at.clamp(0.0, side as f32 - 1.0));
        light[y as usize * from[0] as usize + x as usize]
    };
    let pixel = |index: u32| {
        let at = |pixel: u32, axis: usize| {
            (pixel as f32 + 0.5) * from[axis] as f32 / to[axis] as f32 - 0.5
        };
        let (x, y) = (at(index % to[0], 0), at(index / to[0], 1));
        let (left, top) = (x.floor(), y.floor());
        let row = |y| texel(left, y).lerp(texel(left + 1.0, y), x - left);
        row(top).lerp(row(top + 1.0), y - top)
    };
    (0..to[0] * to[1]).map(pixel).collect()
}

/// In how many percent of the picture's size each way the scene is drawn, and that size.
const SCALES: [(u32, [u32; 2]); 3] = [(100, SIZE), (67, [321, 181]), (50, SIZE)];

/// One for each of the [`SCALES`], with its place there.
fn scenes() -> impl Iterator<Item = (usize, Scene)> {
    let scene = |(place, (percent, size)): (usize, (u32, [u32; 2]))| {
        let mut scene = Scene::new()?;
        scene.stage.settings.render_scale_percent = percent;
        scene.resize(size);
        println!("at {percent}%");
        Some((place, scene))
    };
    SCALES.into_iter().enumerate().filter_map(scene)
}

/// A turned cube before a floor, both lit.
struct Scene {
    stage: Stage,
    size: [u32; 2],
    cube: GpuMesh,
    entities: [hecs::Entity; 2],
}

impl Scene {
    fn new() -> Option<Self> {
        let mut stage = Stage::new()?;
        stage.settings.anti_aliasing = true;
        stage.light.directional_light_dir = Vec3::new(0.6, -0.4, -1.0).normalize().into();
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        Some(Self {
            stage,
            size: SIZE,
            cube,
            entities: some_entities(),
        })
    }

    fn resize(&mut self, size: [u32; 2]) {
        (self.stage.renderer.resize(size[0], size[1])).expect("resized");
        self.stage.target = Stage::target(&self.stage.gpu, size);
        self.size = size;
    }

    /// With the cube so far to the right, if it is there. Returns the light.
    fn draw(&mut self, camera: &CameraView, cube: Option<f32>) -> Vec<Vec3> {
        let floor = Mat4::from_translation(PLACE - Vec3::Z * 1.5)
            * Mat4::from_scale(Vec3::new(20.0, 20.0, 1.0));
        let thing = |entity: usize, model| Thing {
            entity: self.entities[entity],
            mesh: &self.cube,
            model,
            palette: &[],
        };
        let mut things = vec![thing(0, floor)];
        if let Some(aside) = cube {
            let at = Mat4::from_translation(PLACE + Vec3::Y * aside);
            things.push(thing(1, at * Mat4::from_rotation_z(0.5)));
        }
        self.stage.draw(camera, &things);
        self.stage.hdr()
    }

    fn supersampled(&mut self, camera: &CameraView, cube: Option<f32>) -> Vec<Vec3> {
        self.stage.supersample = Some(jitter);
        let light = self.draw(camera, cube);
        self.stage.supersample = None;
        light
    }
}

#[test]
fn a_still_picture_gets_smooth_edges_and_then_stands() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        let reference = scene.supersampled(&camera, Some(0.0));
        scene.stage.settings.anti_aliasing = false;
        let without = off(&scene.draw(&camera, Some(0.0)), &reference);
        scene.stage.settings.anti_aliasing = true;
        for _ in 0..31 {
            scene.draw(&camera, Some(0.0));
        }
        let mut last = scene.draw(&camera, Some(0.0));
        let with = off(&last, &reference);
        println!("without {without}, with {with}");
        let brightest = last.iter().map(|light| light.max_element());
        let brightest = brightest.fold(0.0, f32::max);
        let mut moved = 0.0f32;
        for _ in 0..8 {
            let next = scene.draw(&camera, Some(0.0));
            moved = moved.max(farthest(&next, &last) / brightest);
            last = next;
        }
        println!("moved {moved}");
        assert!(moved < [0.06, 0.06, 0.09][scale], "{moved}");
        assert!(
            with < [0.6, 0.6, 0.75][scale] * without,
            "{with} against {without}"
        );
    }
}

/// A still scene is drawn the same again with each round of the places in the pixel, and so is
/// the mean. Rounding must not throw it about.
#[test]
fn a_still_picture_repeats_itself() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        scene.stage.light.shadow_enabled = 1.0;
        scene.stage.light.directional_light_color = [1.0, 0.98, 0.95];
        for _ in 0..80 {
            scene.draw(&camera, Some(0.0));
        }
        let round = [8, 18, 32][scale];
        let frames = (0..4 * round).map(|_| scene.draw(&camera, Some(0.0)));
        let frames: Vec<_> = frames.collect();
        let rounds = frames.iter().zip(&frames[round..]);
        let apart = rounds.map(|(a, b)| farthest(a, b)).fold(0.0, f32::max);
        println!("apart {apart}");
        assert!(apart < [0.002, 0.004, 0.006][scale], "{apart}");
    }
}

/// The light turns from red to white, and nothing moves.
#[test]
fn a_light_that_goes_out_leaves_no_glow() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        let mut run = |color: [f32; 3]| -> Vec<Vec<Vec3>> {
            scene.stage.shot.cut += 1;
            scene.stage.light.directional_light_color = color;
            for _ in 0..72 {
                scene.draw(&camera, Some(0.0));
            }
            scene.stage.light.directional_light_color = [1.0; 3];
            (0..64).map(|_| scene.draw(&camera, Some(0.0))).collect()
        };
        let (after, without) = (run([5.0, 1.0, 1.0]), run([1.0; 3]));
        let left = [0, 7, 19, 39, 63].map(|frame| farthest(&after[frame], &without[frame]));
        println!("glow {left:?}");
        assert!(left[1] < [0.07, 0.13, 0.3][scale], "{left:?}");
        assert!(left[4] < [0.007, 0.04, 0.06][scale], "{left:?}");
    }
}

#[test]
fn a_cut_and_a_lost_frame_begin_anew() {
    for (_, mut scene) in scenes() {
        let mut aside = front();
        aside.look_at(PLACE + Vec3::new(-10.0, 2.0, 1.0), PLACE);
        let (front, aside) = (front().view(), aside.view());
        // The very first one is recorded, and never submitted.
        scene.stage.record(&front, &[]);
        let first = scene.draw(&front, Some(0.0));
        let second = scene.draw(&front, Some(0.0));
        assert_ne!(first, second, "another place in the pixel");

        scene.draw(&aside, Some(0.0));
        scene.stage.shot.cut += 1;
        assert_eq!(scene.draw(&front, Some(0.0)), first, "after a cut");
        assert_eq!(scene.draw(&front, Some(0.0)), second);

        // Recorded, and never submitted.
        scene.stage.record(&aside, &[]);
        assert_eq!(scene.draw(&front, Some(0.0)), first, "after a lost frame");

        scene.stage.settings.anti_aliasing = false;
        scene.draw(&aside, Some(0.0));
        assert!(scene.stage.renderer.resolve.is_none(), "nothing is kept");
        scene.stage.settings.anti_aliasing = true;
        assert_eq!(scene.draw(&front, Some(0.0)), first, "after it was off");
    }
}

/// Each of these makes the images anew, and none may show what the ones before it had.
#[test]
fn another_size_or_scale_begins_anew() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    let camera = front().view();
    let mut two = |percent, size, view| {
        scene.stage.settings.render_scale_percent = percent;
        scene.stage.debug_view = view;
        if scene.size != size {
            scene.resize(size);
        }
        [(); 2].map(|_| (scene.draw(&camera, Some(0.0)), scene.stage.picture()))
    };
    let other = [321, 181];
    let first = two(67, SIZE, DebugView::None);
    let whole = two(100, SIZE, DebugView::None);
    assert!(first != whole);
    assert!(two(67, SIZE, DebugView::None) == first, "after 100%");
    // Values are shown in the picture's own size, whatever the scale is.
    let values = two(67, SIZE, DebugView::Depth);
    assert!(two(67, SIZE, DebugView::None) == first, "after values");
    // They have no light, so the picture is all there is to compare.
    let again = two(100, SIZE, DebugView::Depth);
    assert!(again[1].1 == values[1].1);
    let half = two(50, other, DebugView::None);
    assert_eq!(half[0].0.len(), (other[0] * other[1]) as usize);
    assert!(
        two(67, SIZE, DebugView::None) == first,
        "after another size"
    );
    assert!(two(50, other, DebugView::None) == half);
    assert!(two(100, SIZE, DebugView::None) == whole);
}

/// It crosses the picture with its shadow, and half a second later nobody can tell.
#[test]
fn what_moves_leaves_nothing_behind() {
    for (_, mut scene) in scenes() {
        let camera = front().view();
        let [lit, shaded] = [0.0, 1.0].map(|shadow| {
            scene.stage.shot.cut += 1;
            scene.stage.light.shadow_enabled = shadow;
            scene.draw(&camera, Some(0.0))
        });
        assert!(unlike(&lit, &shaded) > 50, "there is a shadow");
        scene.stage.shot.cut += 1;
        // As many frames, for the same place in the pixel.
        let empty: Vec<_> = (0..64).map(|_| scene.draw(&camera, None)).collect();
        let empty = &empty[63];
        scene.stage.shot.cut += 1;
        let cross = |frames: i32| (0..frames).map(move |frame| (frame - frames / 2) as f32 * 0.4);
        for aside in cross(32) {
            scene.draw(&camera, Some(aside));
        }
        for _ in 0..31 {
            scene.draw(&camera, None);
        }
        let after = scene.draw(&camera, None);
        let left = unlike(&after, empty);
        println!("left {left}, {}", farthest(&after, empty));
        assert!(left < 3, "{left}");
    }
}

#[test]
fn a_particle_that_is_gone_leaves_nothing_behind() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        // As many frames, for the same place in the pixel.
        let empties: Vec<_> = (0..64).map(|_| scene.draw(&camera, None)).collect();
        let empty = &empties[55];
        scene.stage.shot.cut += 1;
        for _ in 0..40 {
            scene.draw(&camera, None);
        }
        scene.stage.emitters = vec![super::particles::emitter(PLACE)];
        for _ in 0..8 {
            scene.draw(&camera, None);
        }
        assert!(farthest(&scene.stage.hdr(), empty) > 0.2, "it is there");
        scene.stage.emitters.clear();
        for _ in 0..7 {
            scene.draw(&camera, None);
        }
        let after = scene.draw(&camera, None);
        let left = unlike(&after, empty);
        println!("left {left}, {}", farthest(&after, empty));
        // In a smaller scene these are at the horizon, which is not smooth again after 8 frames.
        assert!(left < [10, 15, 30][scale], "{left}");
        for _ in 0..8 {
            scene.draw(&camera, None);
        }
        let later = unlike(&scene.stage.hdr(), &empties[63]);
        println!("left {later} later");
        assert!(later < 5, "{later}");
    }
}

/// Wires that fall one frame after the other, before the dark and beside a pole that stays.
#[test]
fn a_wire_that_moves_leaves_nothing_behind() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        let mut draw = |height: Option<f32>| {
            let thing = |entity: usize, at, scale| Thing {
                entity: scene.entities[entity],
                mesh: &scene.cube,
                model: Mat4::from_translation(PLACE + at) * Mat4::from_scale(scale),
                palette: &[],
            };
            let mut things = vec![thing(0, Vec3::Y, Vec3::new(0.1, 0.1, 6.0))];
            if let Some(height) = height {
                // As wide as a pixel.
                things.push(thing(1, Vec3::Z * height, Vec3::new(0.05, 8.0, 0.045)));
            }
            scene.stage.draw(&camera, &things);
            scene.stage.hdr()
        };
        // Whole rounds of the places in the pixel, so that what comes after has the same ones.
        let empty: Vec<_> = (0..[112, 126, 128][scale]).map(|_| draw(None)).collect();
        for frame in 0..40 {
            draw(Some(3.0 - frame as f32 * 0.14));
        }
        let after = empty[40..48].iter();
        let left: Vec<_> = after.map(|empty| unlike(&draw(None), empty)).collect();
        println!("left {left:?}");
        assert!(left.iter().sum::<usize>() < [1, 1, 10][scale]);

        // One that stood still is not known to be gone. It fades.
        for _ in 0..40 {
            draw(Some(0.0));
        }
        for _ in 0..23 {
            draw(None);
        }
        let left = unlike(&draw(None), &empty[111]);
        println!("left {left} of one that stood");
        assert!(left < 3, "{left}");
    }
}

/// Half a pixel wide, so half of the frames miss it, and each time all around it is dark.
#[test]
fn a_thin_wire_stays() {
    for (scale, mut scene) in scenes() {
        let mut draw = |frame: i32, (pan, rest): (f32, f32), supersample: bool| {
            let mut camera = front();
            camera.look_at(
                camera.position,
                PLACE + Vec3::Y * ((frame - 39) as f32 * pan),
            );
            let thing = |entity: usize, model| Thing {
                entity: scene.entities[entity],
                mesh: &scene.cube,
                model,
                palette: &[],
            };
            // A metre is about 22 pixels.
            let wire = |scale| {
                Mat4::from_translation(PLACE) * Mat4::from_rotation_x(0.1) * Mat4::from_scale(scale)
            };
            let things = [
                thing(0, wire(Vec3::new(0.02, 0.022, 6.0))),
                thing(1, wire(Vec3::new(0.02, 12.0, 0.022))),
            ];
            scene.stage.supersample = supersample.then_some(jitter as _);
            let mut view = camera.view();
            view.camera_from_relative *= Mat4::from_translation(Vec3::Y * rest);
            scene.stage.draw(&view, &things);
            scene.stage.supersample = None;
            scene
                .stage
                .hdr()
                .iter()
                .map(|light| light.element_sum())
                .sum::<f32>()
        };
        let mut all = true;
        // The last is what the place of the editor's camera lacks.
        for turn in [
            (0.0, 0.0),
            (0.01, 0.0),
            (0.04, 0.0),
            (0.15, 0.0),
            (0.0, 0.0004),
        ] {
            let light: Vec<f32> = (0..40).map(|frame| draw(frame, turn, false)).collect();
            let whole = draw(39, turn, true);
            let light = light[32..].iter().map(|light| light / whole);
            let (least, most) = light.fold((f32::MAX, 0.0f32), |(a, b), l| (a.min(l), b.max(l)));
            println!("pan {turn:?}: {least} to {most} of its light");
            all &= least > [0.8, 0.75, 0.75][scale] && most < 1.1;
        }
        assert!(all);
    }
}

/// A plate that goes a pixel to the right with each frame. One side of it is in the middle of
/// a pixel, so half of the frames have it there and half have the sky.
#[test]
fn the_side_of_what_moves_does_not_flicker() {
    for (_, mut scene) in scenes() {
        let camera = front();
        // At 10 m.
        let pixel = 20.0 * (camera.fov / 2.0).tan() / scene.size[1] as f32;
        let camera = camera.view();
        let light: Vec<f32> = (0..32)
            .map(|frame| {
                let middle = (frame as f32 - 16.0 + 3.75) * pixel;
                let plate = Thing {
                    entity: scene.entities[0],
                    mesh: &scene.cube,
                    model: Mat4::from_translation(PLACE + Vec3::Y * middle)
                        * Mat4::from_scale(Vec3::new(0.001, 6.5 * pixel, 4.0)),
                    palette: &[],
                };
                scene.stage.draw(&camera, &[plate]);
                let hdr = scene.stage.hdr();
                hdr.iter().map(|light| light.element_sum()).sum()
            })
            .collect();
        let change = |two: &[f32]| (two[1] / two[0] - 1.0).abs();
        let most = light[8..].windows(2).map(change).fold(0.0, f32::max);
        println!("side {most}");
        assert!(most < 0.04, "{most}");
    }
}

/// The camera goes to the side in uneven steps, and the ground's rows go apart by nearly as
/// much as an edge does.
#[test]
fn the_ground_at_the_horizon_keeps_its_mean() {
    for (scale, mut scene) in scenes() {
        let ground = Thing {
            entity: scene.entities[0],
            mesh: &scene.cube,
            model: Mat4::from_translation(PLACE - Vec3::Z * 0.5)
                * Mat4::from_scale(Vec3::new(4000.0, 4000.0, 1.0)),
            palette: &[],
        };
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        let mut eye = PLACE + Vec3::Z * 1.5;
        for frame in 0..24 {
            eye.y += [0.04, 0.12][frame % 2];
            camera.look_at(eye, eye + Vec3::X);
            scene.stage.draw(&camera.view(), &[ground]);
        }
        let resolve = scene.stage.renderer.resolve.as_ref().expect("it resolves");
        let surface = read_back(&scene.stage.gpu, resolve.surface()).expect("read");
        let surface: Vec<[u16; 4]> = bytemuck::pod_collect_to_vec(&surface);
        // The horizon is in the middle, and new ground comes in at the side.
        let [width, height] = scene.size.map(|side| side as usize);
        let rows = surface.chunks(width).skip(height / 2 + 2).take(18);
        let inner = rows.flat_map(|row| &row[32..width - 32]);
        let least = inner
            .map(|surface| half(surface[1]))
            .fold(f32::MAX, f32::min);
        assert!(
            least >= [8.0, 5.0, 4.0][scale],
            "{least} frames in the mean"
        );
    }
}

/// The sky has no velocity of its own, and the floor's edge runs before it.
#[test]
fn a_turning_camera_keeps_the_picture_sharp() {
    for (scale, mut scene) in scenes() {
        let sky = Sky::default();
        let air = Arc::new(Atmosphere::new(&sky));
        scene.stage.sky = Some(DrawnSky::new(air, &sky, Vec3::ONE));
        scene.stage.leave_out_indirect_light();
        let turned = |frame: i32| {
            let angle = frame as f32 * 0.004;
            let mut camera = front();
            let eye = camera.position;
            camera.look_at(
                eye,
                eye + Vec3::new(10.0 * angle.cos(), 10.0 * angle.sin(), 0.5),
            );
            camera.view()
        };
        for frame in 0..32 {
            scene.draw(&turned(frame), Some(0.0));
        }
        let with = scene.draw(&turned(32), Some(0.0));
        let reference = scene.supersampled(&turned(32), Some(0.0));
        scene.stage.settings.anti_aliasing = false;
        let size = scene.size;
        let smaller = render_size(size, SCALES[scale].0);
        scene.resize(smaller);
        let without = scene.draw(&turned(32), Some(0.0));
        let without = off(&enlarged(&without, smaller, size), &reference);
        let with = off(&with, &reference);
        println!("off by {with}, without {without}");
        assert!(
            with < [0.7, 1.0, 0.9][scale] * without,
            "{with} against {without}"
        );
        assert!(with < [0.0018, 0.0032, 0.0035][scale], "{with}");
    }
}

/// A spark that flies over a wall of small stones, each of them an edge.
#[test]
fn a_spark_over_a_pattern_leaves_no_trail() {
    for (scale, mut scene) in scenes() {
        let camera = front();
        let pixel = 20.0 * (camera.fov / 2.0).tan() / scene.size[1] as f32;
        let camera = camera.view();
        let stones: Vec<_> = (0..40 * 24)
            .filter(|at| (at % 40 + at / 40) % 2 == 0)
            .map(|at| {
                (
                    Vec3::new(0.0, (at % 40) as f32 - 20.0, (at / 40) as f32 - 12.0),
                    0,
                )
            })
            .collect();
        let stones = scene.stage.cubes(&stones);
        let mut run = |has_spark: bool| -> Vec<Vec<Vec3>> {
            scene.stage.shot.cut += 1;
            let frame = |frame: usize| {
                let wall = Thing {
                    entity: scene.entities[0],
                    mesh: &stones,
                    model: Mat4::from_translation(PLACE + Vec3::X)
                        * Mat4::from_scale(Vec3::splat(0.3)),
                    palette: &[],
                };
                scene.stage.emitters.clear();
                if has_spark && (36..76).contains(&frame) {
                    let aside = (frame as f32 - 56.0) * 1.5 * pixel;
                    let mut spark = super::particles::emitter(PLACE + Vec3::Y * aside);
                    spark.entity_guid = uuid::Uuid::from_u128(frame as u128);
                    spark.visual.size_start = 1.5 * pixel;
                    spark.visual.size_end = 1.5 * pixel;
                    spark.visual.color_start = [5.0, 5.0, 5.0, 1.0];
                    spark.visual.color_end = [5.0, 5.0, 5.0, 1.0];
                    scene.stage.emitters.push(spark);
                }
                scene.stage.draw(&camera, &[wall]);
                scene.stage.hdr()
            };
            (0..84).map(frame).collect()
        };
        let (with, without) = (run(true), run(false));
        let width = scene.size[0] as usize;
        // What it adds, all of it and more than 5 pixels behind it.
        let light = |frame: usize, least: f32| {
            let at = width as f32 / 2.0 + (frame as f32 - 56.0) * 1.5;
            let off = with[frame].iter().zip(&without[frame]).enumerate();
            let off = off.filter(|(index, _)| (at - (index % width) as f32).abs() >= least);
            off.map(|(_, (a, b))| (*a - *b).element_sum()).sum::<f32>()
        };
        let whole: f32 = (56..76).map(|frame| light(frame, 0.0)).sum();
        let trail = (56..76).map(|frame| light(frame, 5.0)).sum::<f32>() / whole;
        let after = [76, 77, 78, 80].map(|frame| light(frame, 0.0) / whole * 20.0);
        println!("trail {trail} of {whole}, after it {after:?}");
        assert!(trail.abs() < 0.005, "{trail}");
        assert!(after[3].abs() < [0.005, 0.02, 0.02][scale], "{after:?}");
    }
}

/// Something thin that stands before a wall that slides.
#[test]
fn a_thin_wire_stays_before_what_moves() {
    for (scale, mut scene) in scenes() {
        // Both sides of the wire are darker than the wall, or one would make up for the other.
        scene.stage.light.directional_light_dir = Vec3::new(1.0, 0.0, -1.0).normalize().into();
        let camera = front();
        let pixel = 20.0 * (camera.fov / 2.0).tan() / scene.size[1] as f32;
        let camera = camera.view();
        let width = scene.size[0] as usize;
        for (far, step) in [(3.0, 0.0), (3.0, 0.3), (3.0, 2.0), (0.3, 0.3)] {
            scene.stage.shot.cut += 1;
            let mut draw = |frame: i32, has_wire: bool, supersample: bool| {
                let wall = Thing {
                    entity: scene.entities[0],
                    mesh: &scene.cube,
                    model: Mat4::from_translation(
                        PLACE + Vec3::new(far, frame as f32 * step * pixel, 0.0),
                    ) * Mat4::from_scale(Vec3::new(0.01, 60.0, 30.0)),
                    palette: &[],
                };
                let wire = Thing {
                    entity: scene.entities[1],
                    model: Mat4::from_translation(PLACE + Vec3::Y * 0.4 * pixel)
                        * Mat4::from_scale(Vec3::new(0.7 * pixel, 0.7 * pixel, 6.0))
                        * Mat4::from_rotation_z(0.7),
                    ..wall
                };
                scene.stage.supersample = supersample.then_some(jitter as _);
                scene
                    .stage
                    .draw(&camera, &[wall, wire][..1 + usize::from(has_wire)]);
                scene.stage.supersample = None;
                scene.stage.hdr()
            };
            let is_near = |at: usize| (at % width).abs_diff(width / 2) <= 3;
            // Only around the wire: the rounding of the whole wall is more than a wire.
            let sum = |light: &[Vec3]| {
                let near = light.iter().enumerate().filter(|(at, _)| is_near(*at));
                near.map(|(_, light)| light.element_sum()).sum::<f32>()
            };
            let all: Vec<_> = (0..64).map(|frame| draw(frame, true, false)).collect();
            let empty = draw(64, false, true);
            let wall = sum(&empty);
            let whole = sum(&draw(64, true, true)) - wall;
            // And none of it is where the wall has gone since.
            let aside = |light: &Vec<Vec3>| {
                let off = light.iter().zip(&empty).enumerate();
                let off = off.filter(|(at, _)| !is_near(*at));
                off.map(|(_, (a, b))| (*a - *b).abs().max_element())
                    .fold(0.0, f32::max)
            };
            let copies = all[32..].iter().map(aside).fold(0.0, f32::max);
            println!("wire has a copy of {copies}, of {}", empty[width * 20 + 20]);
            let all: Vec<_> = all.iter().map(|light| sum(light)).collect();
            let light = all[32..].iter().map(|light| (light - wall) / whole);
            let (least, most) = light.fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l), b.max(l)));
            println!("wire {far} m before a step of {step}: {least} to {most} of {whole}");
            // A smaller scene keeps too little of it before something that slides close behind it.
            let fades = scale > 0 && far < 1.0;
            let (at_least, steady) = if fades { (0.25, 0.3) } else { (0.8, 0.15) };
            assert!(least > at_least && most < 1.15, "{least} to {most}");
            assert!(most - least < steady, "{least} to {most}");
            assert!(copies < 0.002, "{copies}");
        }
    }
}

/// A cube that goes by behind a post.
#[test]
fn what_moves_behind_a_post_leaves_nothing() {
    for (scale, mut scene) in scenes() {
        let camera = front().view();
        let mut run = |has_cube: bool| -> Vec<Vec<Vec3>> {
            scene.stage.shot.cut += 1;
            scene.stage.light.shadow_enabled = 1.0;
            let frame = |frame: i32| {
                let thing = |entity: usize, at, scale| Thing {
                    entity: scene.entities[entity],
                    mesh: &scene.cube,
                    model: Mat4::from_translation(PLACE + at) * Mat4::from_scale(scale),
                    palette: &[],
                };
                let post = thing(0, Vec3::Y * 0.2, Vec3::new(0.3, 0.31, 6.0));
                let aside = (frame - 40) as f32 * 0.2;
                let cube = thing(1, Vec3::new(2.5, aside, 0.0), Vec3::splat(1.0));
                let is_there = has_cube && (30..50).contains(&frame);
                scene
                    .stage
                    .draw(&camera, &[post, cube][..1 + usize::from(is_there)]);
                scene.stage.hdr()
            };
            (0..90).map(frame).collect()
        };
        let (with, without) = (run(true), run(false));
        let left: Vec<_> = [50, 54, 58, 66, 74, 89]
            .map(|frame| unlike(&with[frame], &without[frame]))
            .into();
        println!("left {left:?}");
        assert!(left[0] < [6, 15, 25][scale] && left[5] == 0, "{left:?}");
    }
}

/// A spark that stands beside an edge does not make it flicker.
#[test]
fn a_still_spark_leaves_the_edge_beside_it() {
    for (scale, mut scene) in scenes() {
        let camera = front();
        let pixel = 20.0 * (camera.fov / 2.0).tan() / scene.size[1] as f32;
        let camera = camera.view();
        let mut run = |spark: Option<f32>| {
            scene.stage.shot.cut += 1;
            scene.stage.emitters.clear();
            let plate = Thing {
                entity: scene.entities[0],
                mesh: &scene.cube,
                model: Mat4::from_translation(PLACE - Vec3::Y * 5.0 + Vec3::X)
                    * Mat4::from_scale(Vec3::new(0.01, 10.0, 6.0)),
                palette: &[],
            };
            let [width, height] = scene.size.map(|side| side as usize);
            let edge = |frame: u128| {
                scene.stage.emitters.clear();
                if let Some(aside) = spark {
                    // Each frame has its own, as there.
                    let mut spark = super::particles::emitter(PLACE + Vec3::Y * aside * pixel);
                    spark.entity_guid = uuid::Uuid::from_u128(1000 + frame);
                    spark.visual.size_start = 1.5 * pixel;
                    spark.visual.size_end = 1.5 * pixel;
                    spark.visual.color_start = [5.0, 5.0, 5.0, 1.0];
                    spark.visual.color_end = [5.0, 5.0, 5.0, 1.0];
                    scene.stage.emitters.push(spark);
                }
                scene.stage.draw(&camera, &[plate]);
                let light = scene.stage.hdr();
                let at = |row: usize, aside: usize| {
                    light[(height / 2 + row - 2) * width + width / 2 + aside - 1].x
                };
                // Of the plate one pixel from its edge, and at it.
                [0, 1].map(|aside| [0, 1, 2, 3].map(|row| at(row, aside)))
            };
            (0..108).map(edge).collect::<Vec<_>>()
        };
        for spark in [None, Some(2.5), Some(2.0)] {
            let edge = run(spark);
            let by = [0, 1].map(|aside| {
                let by = [0, 1, 2, 3].map(|row| {
                    let light = edge[72..].iter().map(|light| light[aside][row]);
                    let (least, most) =
                        light.fold((f32::MAX, 0.0f32), |(a, b), l| (a.min(l), b.max(l)));
                    most - least
                });
                by.into_iter().fold(0.0, f32::max)
            });
            println!("beside it {spark:?}: {by:?}");
            // At 2 pixels a texel of the spark itself is on the edge, and a spark comes and
            // goes with each frame at any scale. At 50% it covers the edge.
            let most = match spark {
                Some(2.0) => [0.002, 0.03, f32::MAX],
                _ => [0.002, 0.01, 0.12],
            };
            assert!(by[0] < 0.01 && by[1] < most[scale], "{by:?}");
        }
    }
}

/// A wall with a pattern that slides by itself, and before it a wire that is taken away, or a
/// cube that falls.
#[test]
fn a_pattern_that_moves_forgets_what_was_before_it() {
    for (scale, mut scene) in scenes() {
        let camera = front();
        let pixel = 20.0 * (camera.fov / 2.0).tan() / scene.size[1] as f32;
        let camera = camera.view();
        // Turned by 45 degrees they are a closed wall in folds, one side light and one dark.
        let folds: Vec<_> = (0..200)
            .map(|at| at as f32 - 150.0)
            .map(|at| (Vec3::new(at, at, 0.0), 0))
            .collect();
        let folds = scene.stage.cubes(&folds);
        scene.stage.light.directional_light_dir = Vec3::new(0.7, 0.5, -0.2).normalize().into();
        let mut run = |before_it: &dyn Fn(i32) -> Option<Mat4>, frames: i32| -> Vec<Vec3> {
            scene.stage.shot.cut += 1;
            for frame in 0..frames {
                let wall = Thing {
                    entity: scene.entities[0],
                    mesh: &folds,
                    model: Mat4::from_translation(
                        PLACE + Vec3::new(3.0, frame as f32 * 2.0 * pixel, 0.0),
                    ) * Mat4::from_scale(Vec3::new(5.5 * pixel, 5.5 * pixel, 30.0))
                        * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_4),
                    palette: &[],
                };
                let mut things = vec![wall];
                things.extend(before_it(frame).map(|model| Thing {
                    entity: scene.entities[1],
                    mesh: &scene.cube,
                    model: Mat4::from_translation(PLACE) * model,
                    palette: &[],
                }));
                scene.stage.draw(&camera, &things);
            }
            scene.stage.hdr()
        };

        let wire = Mat4::from_translation(Vec3::Y * 0.4 * pixel)
            * Mat4::from_scale(Vec3::new(0.7 * pixel, 0.7 * pixel, 6.0));
        let (with, without) = (
            run(&|frame| (frame < 64).then_some(wire), 128),
            run(&|_| None, 128),
        );
        let stays = farthest(&with, &without);
        println!("stays {stays}");
        assert!(stays < 0.04, "{stays}");

        let fall = |frame: i32| Mat4::from_translation(Vec3::Z * (50 - 2 * frame) as f32 * pixel);
        let (with, without) = (run(&|frame| Some(fall(frame)), 50), run(&|_| None, 50));
        // It is 48 pixels below the middle, and nothing of it is above.
        let above = scene
            .size
            .map(|side| side as usize)
            .iter()
            .product::<usize>()
            / 2;
        let trail = unlike(&with[..above], &without[..above]);
        println!("stays {trail} pixels of a cube");
        // With half of the texels a pattern takes longer to be there again.
        assert!(trail < [10, 60, 700][scale], "{trail}");
    }
}
