//! The grid, the debug lines and the outline: over the finished picture, without its jitter.
use super::*;
use crate::engine::debug_draw::DebugLineVertex;
use crate::engine::rendering::rendering_3d::deferred::supersample::{jitter, SAMPLES};
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
use vulkano::memory::allocator::MemoryTypeFilter;

/// A stage in the dark: whatever shows is drawn over it.
fn dark() -> Option<Stage> {
    let mut stage = Stage::new()?;
    stage.light.directional_light_intensity = 0.0;
    Some(stage)
}

/// White lines, that something can hide or not.
fn lines(stage: &Stage, lines: &[[Vec3; 2]], can_be_hidden: bool) -> DebugDrawData {
    let vertices = lines.iter().flatten().map(|place| DebugLineVertex {
        position: place.to_array(),
        color: [1.0; 4],
    });
    let count = vertices.clone().count() as u32;
    let buffer = Buffer::from_iter(
        stage.gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::VERTEX_BUFFER,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        vertices.collect::<Vec<_>>(),
    );
    let mut data = DebugDrawData::empty();
    let (buffer, buffers) = (buffer.expect("a buffer"), &mut data);
    match can_be_hidden {
        true => (buffers.depth_buffer, buffers.depth_vertex_count) = (Some(buffer), count),
        false => (buffers.overlay_buffer, buffers.overlay_vertex_count) = (Some(buffer), count),
    }
    data
}

/// The outline of the frame's first thing.
fn green(first: &Thing) -> Outline {
    Outline {
        first: vec![DrawnInstance {
            instance: 0,
            mesh: 0,
            model: first.model,
        }],
        first_color: [0.0, 1.0, 0.0],
        scale: 1.0,
        ..Default::default()
    }
}

fn lit(picture: &[[u8; 4]]) -> usize {
    picture.iter().filter(|pixel| pixel[1] > 8).count()
}

fn is_black(picture: &[[u8; 4]]) -> bool {
    picture.iter().all(|&[r, g, b, _]| [r, g, b] == [0; 3])
}

fn turned(entity: hecs::Entity, mesh: &GpuMesh) -> Thing<'_> {
    Thing {
        entity,
        mesh,
        model: Mat4::from_translation(PLACE)
            * Mat4::from_rotation_z(0.5)
            * Mat4::from_rotation_y(0.4)
            * Mat4::from_scale(Vec3::splat(4.0)),
        palette: &[],
    }
}

#[test]
fn what_is_drawn_over_the_picture_stands_still_when_the_scene_jitters() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let thing = turned(entity, &cube);
    let across = [[
        PLACE - Vec3::new(0.0, 5.0, 2.0),
        PLACE + Vec3::new(0.0, 5.0, 3.0),
    ]];
    let mut low = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    low.look_at(Vec3::new(3.0, 4.0, 2.0), Vec3::new(13.0, 6.0, 0.0));
    // To the horizon, where its depth is next to none and the sky has none. A slope makes
    // that cross the pixels at every height.
    let ground = Thing {
        model: Mat4::from_translation(Vec3::new(3.0, 4.0, -0.5))
            * Mat4::from_rotation_x(0.2)
            * Mat4::from_scale(Vec3::new(4000.0, 4000.0, 1.0)),
        ..thing
    };
    for what in ["the grid", "a line", "an outline", "that of the ground"] {
        let things = match what {
            "an outline" => vec![thing],
            "that of the ground" => vec![ground],
            _ => vec![],
        };
        stage.grid = what == "the grid";
        stage.lines = match what {
            "a line" => lines(&stage, &across, true),
            _ => DebugDrawData::empty(),
        };
        stage.outline = match what {
            "an outline" | "that of the ground" => green(&things[0]),
            _ => Outline::default(),
        };
        let camera = match what {
            "the grid" | "that of the ground" => low.view(),
            _ => front().view(),
        };
        let mut picture = |jitter| {
            stage.jitter = jitter;
            stage.draw(&camera, &things);
            stage.picture()
        };
        let still = picture(Vec2::ZERO);
        assert!(lit(&still) > 100, "{what}: {} pixels", lit(&still));
        for sample in 0..SAMPLES {
            assert!(picture(jitter(sample)) == still, "{what}, sample {sample}");
        }
    }
}

/// Where a surface ends, the jittered depth of a pixel is that of the surface in one frame and
/// of what is behind it in the next. What lies along such an edge must not follow it.
#[test]
fn what_lies_along_an_edge_stands_still_when_the_scene_jitters() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [first, second, third] = some_entities();
    let turned_box = turned(first, &cube);
    let plate = |entity: hecs::Entity, at: Vec3, size: Vec3| Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(at) * Mat4::from_scale(size),
        palette: &[],
    };
    // Close behind the box: less than a tenth of the depth from its far edges.
    let wall = plate(second, PLACE + Vec3::X * 4.0, Vec3::new(0.1, 30.0, 30.0));
    // Two blocks side by side, the second a little nearer: so they stand in a level.
    let block = plate(first, PLACE, Vec3::splat(2.0));
    let neighbour = plate(third, PLACE + Vec3::new(-0.4, 1.8, 0.4), Vec3::splat(2.0));
    // The ground, which ends before the camera does.
    let floor = plate(
        second,
        Vec3::new(8.0, 4.0, -0.5),
        Vec3::new(10.0, 10.0, 1.0),
    );
    // The edges of the box, as a collision shape has them.
    let corner = |index: usize| {
        let side = |axis: usize| (index >> axis & 1) as f32 - 0.5;
        let at = Vec3::new(side(0), side(1), side(2));
        turned_box.model.transform_point3(at)
    };
    let edges: Vec<_> = (0..8)
        .flat_map(|from| [1, 2, 4].map(|bit| (from, from | bit)))
        .filter(|(from, to)| from != to)
        .map(|(from, to)| [corner(from), corner(to)])
        .collect();
    let mut low = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    low.look_at(Vec3::new(-6.0, 1.0, 2.0), Vec3::new(13.0, 6.0, 0.0));
    let mut moved = Vec::new();
    for (what, things) in [
        ("the edges of a box", vec![turned_box]),
        ("the edges of a box before a wall", vec![turned_box, wall]),
        ("an outline beside a block", vec![block, neighbour]),
        ("the grid past the edge of a floor", vec![floor]),
    ] {
        stage.grid = what.starts_with("the grid");
        stage.lines = match what.starts_with("the edges") {
            true => lines(&stage, &edges, true),
            false => DebugDrawData::empty(),
        };
        stage.outline = match what.starts_with("an outline") {
            true => green(&things[0]),
            false => Outline::default(),
        };
        let camera = match stage.grid {
            true => low.view(),
            false => front().view(),
        };
        let mut picture = |jitter| {
            stage.jitter = jitter;
            stage.draw(&camera, &things);
            stage.picture()
        };
        let still = picture(Vec2::ZERO);
        assert!(lit(&still) > 100, "{what}: {} pixels", lit(&still));
        for sample in 0..SAMPLES {
            let picture = picture(jitter(sample));
            let off = picture.iter().zip(&still).filter(|(a, b)| a != b).count();
            if off > 0 {
                moved.push(format!("{what}, sample {sample}: {off} pixels"));
            }
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
}

#[test]
fn the_scene_is_drawn_once_more_only_for_what_it_can_hide() {
    let Some(mut stage) = dark() else {
        return;
    };
    stage.jitter = jitter(1);
    let line = [[PLACE, PLACE + Vec3::Y]];
    for can_be_hidden in [false, true] {
        stage.lines = lines(&stage, &line, can_be_hidden);
        stage.draw(&front().view(), &[]);
        let depth = stage.renderer.still_depth_pass.target();
        assert_eq!(depth.is_some(), can_be_hidden);
    }
}

#[test]
fn a_line_before_a_surface_does_not_flicker_and_one_behind_it_is_not_seen() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let things = [turned(entity, &cube)];
    let on_the_cube = |x, y, z| things[0].model.transform_point3(Vec3::new(x, y, z));
    // Before the side to the camera and behind the other, both away from their edges. A line
    // has its own depth in a pixel, and not that of the pixel's middle: one on the surface
    // itself is hidden where that comes nearer in half a pixel.
    let [near, far] = [-0.53, 0.5].map(|x| {
        [
            [on_the_cube(x, -0.35, -0.35), on_the_cube(x, 0.35, 0.3)],
            [on_the_cube(x, 0.3, -0.35), on_the_cube(x, -0.35, 0.35)],
        ]
    });
    let camera = front().view();
    stage.lines = lines(&stage, &near, false);
    stage.draw(&camera, &things);
    let whole = lit(&stage.picture());
    stage.lines = lines(&stage, &near, true);
    stage.draw(&camera, &things);
    let still = stage.picture();
    assert!(whole > 50);
    assert_eq!(lit(&still), whole);
    // One that goes on past the cube, and where the cube is or is not, all around a pixel.
    let past = [[
        PLACE + Vec3::new(5.0, -9.0, -1.0),
        PLACE + Vec3::new(5.0, 9.0, 1.0),
    ]];
    stage.lines = lines(&stage, &past, true);
    stage.draw(&camera, &things);
    let past_still = stage.picture();
    let covered: Vec<_> = stage.depth().iter().map(|&depth| depth > 0.0).collect();
    let [width, height] = SIZE.map(|side| side as usize);
    let is_edge = |pixel: usize| {
        let (x, y) = (pixel % width, pixel / width);
        let rows = y.saturating_sub(1)..=(y + 1).min(height - 1);
        let mut around =
            rows.flat_map(|y| (x.max(1) - 1..=(x + 1).min(width - 1)).map(move |x| y * width + x));
        around.any(|other| covered[other] != covered[pixel])
    };
    assert!(lit(&past_still) > 50, "{} pixels", lit(&past_still));
    for sample in 0..SAMPLES {
        stage.jitter = jitter(sample);
        stage.lines = lines(&stage, &near, true);
        stage.draw(&camera, &things);
        assert!(stage.picture() == still, "on it, sample {sample}");
        stage.lines = lines(&stage, &far, true);
        stage.draw(&camera, &things);
        assert_eq!(lit(&stage.picture()), 0, "behind it, sample {sample}");
        stage.lines = lines(&stage, &past, true);
        stage.draw(&camera, &things);
        let picture = stage.picture();
        let off = (0..picture.len()).filter(|&at| picture[at] != past_still[at]);
        let off = off.filter(|&at| !is_edge(at)).count();
        assert_eq!(off, 0, "past it, sample {sample}");
    }
}

#[test]
fn a_floor_on_the_ground_hides_the_grid() {
    let Some(mut stage) = dark() else {
        return;
    };
    stage.grid = true;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let at = Vec3::new(3.0, 4.0, -0.5);
    let floor = Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(at) * Mat4::from_scale(Vec3::new(4000.0, 4000.0, 1.0)),
        palette: &[],
    };
    for direction in [Vec3::new(0.01, 0.0, -1.0), Vec3::new(1.0, 0.3, -0.9)] {
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.position = Vec3::new(3.3, 4.2, 5.0);
        camera.direction = direction.normalize();
        let camera = camera.view();
        stage.jitter = Vec2::ZERO;
        stage.draw(&camera, &[]);
        assert!(lit(&stage.picture()) > 1000, "there is a grid");
        for jitter in [Vec2::ZERO].into_iter().chain((0..SAMPLES).map(jitter)) {
            stage.jitter = jitter;
            stage.draw(&camera, &[floor]);
            assert!(is_black(&stage.picture()), "{direction}, {jitter}");
        }
    }
}

/// Lines that begin 2 cm behind the edge of a plate and come out three pixels further on, but
/// far away: in each pixel their depth changes by more than the plate is in front of them.
#[test]
fn a_line_that_comes_out_behind_an_edge_is_not_seen_through_it() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let plate = Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(PLACE) * Mat4::from_scale(Vec3::new(0.01, 4.0, 4.0)),
        palette: &[],
    };
    let behind: Vec<_> = (-10..=10)
        .map(|row| {
            let (z, side) = (row as f32 * 0.17, if row % 2 == 0 { 1.0 } else { -1.0 });
            [
                PLACE + Vec3::new(0.02, 1.995 * side, z),
                PLACE + Vec3::new(30.0, 8.6 * side, z * 4.0),
            ]
        })
        .collect();
    let camera = front().view();
    stage.lines = lines(&stage, &behind, true);
    // Where the plate is without a jitter: the lines are drawn without one too.
    stage.draw(&camera, &[plate]);
    let depth = stage.depth();
    for jitter in [Vec2::ZERO].into_iter().chain((0..SAMPLES).map(jitter)) {
        stage.jitter = jitter;
        stage.draw(&camera, &[plate]);
        let picture = stage.picture();
        assert!(lit(&picture) > 20, "{jitter}: they go on past it");
        let through = (0..depth.len()).filter(|&at| depth[at] > 0.0 && picture[at][1] > 8);
        assert_eq!(through.count(), 0, "{jitter}");
    }
}

#[test]
fn what_is_close_behind_a_far_wall_is_hidden() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let entities: [_; 2] = some_entities();
    let camera = front().view();
    let jitters = [Vec2::ZERO].into_iter().chain((0..SAMPLES).map(jitter));
    for (turn, jitter) in jitters.flat_map(|jitter| [(0.0, jitter), (0.2, jitter)]) {
        let place = Mat4::from_translation(PLACE + Vec3::X * 490.0) * Mat4::from_rotation_z(turn);
        let flat = |entity: usize, away, side| Thing {
            entity: entities[entity],
            mesh: &cube,
            model: place
                * Mat4::from_translation(Vec3::X * away)
                * Mat4::from_scale(Vec3::new(0.01, side, side)),
            palette: &[],
        };
        let (behind, wall) = (flat(0, 0.2, 100.0), flat(1, 0.0, 400.0));
        let across = [-1.0, 1.0].map(|end| Vec3::new(0.2, 80.0 * end, 9.0 * end));
        let across = [across.map(|at| place.transform_point3(at))];
        stage.jitter = jitter;
        stage.outline = green(&behind);
        let mut greenest = |things: &[Thing]| {
            stage.draw(&camera, things);
            stage.picture().iter().map(|pixel| pixel[1]).max()
        };
        let (seen, hidden) = (greenest(&[behind]), greenest(&[behind, wall]));
        assert_eq!(seen, Some(255));
        assert!(
            (Some(150)..Some(200)).contains(&hidden),
            "an outline is pale, {turn}, {jitter}: {hidden:?}"
        );
        stage.outline = Outline::default();
        stage.lines = lines(&stage, &across, true);
        stage.draw(&camera, &[wall]);
        assert_eq!(lit(&stage.picture()), 0, "a line, {turn}, {jitter}");
        stage.lines = DebugDrawData::empty();
    }
}

/// 3 mm before a wall that comes nearer to one side of the picture: half a pixel of its slope
/// is more than that, so a depth from the wrong place hides the line.
#[test]
fn a_line_across_the_picture_does_not_flicker_at_the_border() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let [width, height] = SIZE.map(|side| side as usize);
    let camera = front().view();
    for (turned, along, borders) in [
        (
            Mat4::from_rotation_z(0.8),
            Vec3::Y,
            [0, width - 1].map(|x| (0..height).map(|y| y * width + x).collect::<Vec<_>>()),
        ),
        (
            Mat4::from_rotation_y(0.8),
            Vec3::Z,
            [0, height - 1].map(|y| (0..width).map(|x| y * width + x).collect()),
        ),
    ] {
        let wall = Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE)
                * turned
                * Mat4::from_scale(Vec3::new(1.0, 200.0, 200.0)),
            palette: &[],
        };
        let before_it = |at: f32| {
            let on = Vec3::splat(at / 200.0) * along;
            wall.model.transform_point3(on - Vec3::X * 0.503)
        };
        stage.lines = lines(&stage, &[[before_it(-90.0), before_it(90.0)]], true);
        for jitter in [Vec2::ZERO].into_iter().chain((0..SAMPLES).map(jitter)) {
            stage.jitter = jitter;
            stage.draw(&camera, &[wall]);
            let picture = stage.picture();
            for border in &borders {
                let seen = border.iter().filter(|&&at| picture[at][1] > 8).count();
                assert_eq!(seen, 1, "{along}, {jitter}, from pixel {}", border[0]);
            }
        }
    }
}

/// The scene has 67 and 50% of the picture's pixels each way, and what is drawn over it all of
/// them.
#[test]
fn what_is_drawn_over_a_smaller_scene_is_as_fine_as_the_picture() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let thing = turned(entity, &cube);
    let floor = Thing {
        model: Mat4::from_translation(Vec3::new(3.0, 4.0, -0.5))
            * Mat4::from_scale(Vec3::new(4000.0, 4000.0, 1.0)),
        ..thing
    };
    let [before, behind, edge] = [
        [[-0.53, -0.35, -0.35], [-0.53, 0.35, 0.3]],
        [[0.5, -0.35, -0.35], [0.5, 0.35, 0.3]],
        [[-0.5, -0.5, -0.5], [-0.5, -0.5, 0.5]],
    ]
    .map(|ends| [ends.map(|end| thing.model.transform_point3(end.into()))])
    .map(|line| lines(&stage, &line, true));
    let mut low = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    low.look_at(Vec3::new(3.0, 4.0, 2.0), Vec3::new(13.0, 6.0, 0.0));
    // It covers the middle of the last column and no more, so a jitter to the right moves it out
    // of the picture. The line is a meter behind it.
    let on_the_right = |ahead: f32, pixels: f32| {
        let ndc = 1.0 - 2.0 * pixels / SIZE[0] as f32;
        let view = front().view();
        let a_meter = view
            .clip_from_relative()
            .project_point3(Vec3::new(ahead, 1.0, 0.0))
            .x;
        view.position + Vec3::new(ahead, ndc / a_meter, 0.0)
    };
    let plate = Thing {
        model: Mat4::from_translation(on_the_right(10.0, 0.75) + Vec3::Y)
            * Mat4::from_scale(Vec3::new(1e-3, 2.0, 20.0)),
        ..thing
    };
    let last = on_the_right(11.0, 0.5);
    let last = lines(&stage, &[[last - Vec3::Z, last + Vec3::Z]], true);
    let nothing = DebugDrawData::empty;
    for (what, things, lines, grid) in [
        ("the grid", vec![], nothing(), true),
        ("the grid under a floor", vec![floor], nothing(), true),
        ("a line", vec![thing], before, false),
        ("a line behind it", vec![thing], behind, false),
        ("a line on its edge", vec![thing], edge, false),
        ("a line behind the last column", vec![plate], last, false),
        ("an outline", vec![thing], nothing(), false),
    ] {
        stage.grid = grid;
        stage.lines = lines;
        stage.outline = match what {
            "an outline" => green(&things[0]),
            _ => Outline::default(),
        };
        let camera = if grid { low.view() } else { front().view() };
        stage.settings.anti_aliasing = false;
        stage.draw(&camera, &things);
        let whole = stage.picture();
        let is_hidden = ["behind", "under"].iter().any(|word| what.contains(word));
        assert_eq!(lit(&whole) < 20, is_hidden, "{what}: {}", lit(&whole));
        stage.settings.anti_aliasing = true;
        for percent in [67, 50] {
            stage.settings.render_scale_percent = percent;
            for frame in 0..32 {
                stage.draw(&camera, &things);
                let picture = stage.picture();
                let others = picture.iter().zip(&whole).filter(|(a, b)| a != b).count();
                assert_eq!(others, 0, "{what} at {percent}%, frame {frame}");
            }
            let [width, height] = render_size(SIZE, percent);
            let depth = stage.renderer.still_depth_pass.target().expect("a depth");
            let sizes = [&stage.renderer.gbuffer.framebuffer, &depth.framebuffer];
            let sizes = sizes.map(|framebuffer| framebuffer.extent());
            assert_eq!(sizes, [[width, height], SIZE]);
        }
    }
}
