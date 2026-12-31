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

fn lit(picture: &[[u8; 4]]) -> usize {
    picture.iter().filter(|pixel| pixel[1] > 8).count()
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
    let green = |things: &[Thing]| Outline {
        first: vec![DrawnInstance {
            instance: 0,
            mesh: 0,
            model: things[0].model,
        }],
        first_color: [0.0, 1.0, 0.0],
        scale: 1.0,
        ..Default::default()
    };
    let across = [[
        PLACE - Vec3::new(0.0, 5.0, 2.0),
        PLACE + Vec3::new(0.0, 5.0, 3.0),
    ]];
    let mut low = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    low.look_at(Vec3::new(3.0, 4.0, 2.0), Vec3::new(13.0, 6.0, 0.0));
    for what in ["the grid", "a line", "an outline"] {
        let things = match what {
            "an outline" => vec![thing],
            _ => vec![],
        };
        stage.grid = what == "the grid";
        stage.lines = match what {
            "a line" => lines(&stage, &across, true),
            _ => DebugDrawData::empty(),
        };
        stage.outline = match what {
            "an outline" => green(&things),
            _ => Outline::default(),
        };
        let camera = if stage.grid {
            low.view()
        } else {
            front().view()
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

#[test]
fn a_line_on_a_surface_does_not_flicker_and_one_behind_it_is_not_seen() {
    let Some(mut stage) = dark() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let things = [turned(entity, &cube)];
    let on_the_cube = |x, y, z| things[0].model.transform_point3(Vec3::new(x, y, z));
    // The side to the camera and the one behind, both away from their edges.
    let [near, far] = [-0.5, 0.5].map(|x| {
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
    // A line has its own depth in a pixel, and not that of the pixel's middle: where the
    // surface comes nearer in half a pixel, it hides the line.
    let still = stage.picture();
    eprintln!("{} of {whole} pixels are seen", lit(&still));
    assert!(whole > 50 && lit(&still) * 2 > whole);
    for sample in 0..SAMPLES {
        stage.jitter = jitter(sample);
        stage.lines = lines(&stage, &near, true);
        stage.draw(&camera, &things);
        assert!(stage.picture() == still, "on it, sample {sample}");
        stage.lines = lines(&stage, &far, true);
        stage.draw(&camera, &things);
        assert_eq!(lit(&stage.picture()), 0, "behind it, sample {sample}");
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
        for sample in 0..SAMPLES {
            stage.jitter = jitter(sample);
            stage.draw(&camera, &[floor]);
            assert_eq!(lit(&stage.picture()), 0, "{direction}, sample {sample}");
        }
    }
}
