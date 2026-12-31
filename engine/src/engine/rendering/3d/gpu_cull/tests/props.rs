use super::*;
use crate::engine::camera::Camera3D;
use crate::engine::rendering::rendering_3d::{cascades_around, cull_views, PropArena};
use game_shared::props::Prop;
use glam::Vec2;
use std::time::{Duration, Instant};

/// A metre wide with a different number of triangles at each level.
fn mesh(gpu: &GpuContext) -> GpuMesh {
    let detail = Detail::of([0.0, 0.02, 0.06, 0.15]);
    let coarse = [9, 6, 3].map(|count| vec![0; count]);
    let staged = gpu
        .geometry
        .stage(&[Vertex3D::default(); 3], &[0; 12], &coarse, detail)
        .unwrap();
    GpuMesh {
        geometry: gpu.geometry.place(staged).unwrap(),
        center: Vec3::ZERO,
        radius: 1.0,
        aabb_min: Vec3::splat(-0.5),
        aabb_max: Vec3::splat(0.5),
    }
}

fn prop(x: f32) -> Prop {
    Prop {
        place: Vec3::X * x,
        size: 1.0,
        heading: Vec2::X,
        kind: 0,
    }
}

#[test]
fn prop_pages_have_one_place_and_one_copy() {
    let Some(mut scene) = Scene::with(0, 0, 0) else {
        return;
    };
    let gpu = scene.gpu.clone();
    let mesh = mesh(&gpu);
    let lists = [[1], [1]];
    let mut arena = PropArena::new(
        gpu.geometry.clone(),
        &[(7, &mesh)],
        lists.each_ref().map(|n| n.as_slice()),
        Vec3::X,
    )
    .unwrap();
    let stager = arena.stager();
    assert!(stager.stage(2, vec![]).is_err());
    assert!(stager.stage(0, vec![]).is_err());
    assert!(stager
        .stage(
            0,
            vec![Prop {
                kind: 1,
                ..prop(1.0)
            }]
        )
        .is_err());
    assert!(arena.show(0).is_err());
    for id in [1, 0] {
        let page = stager
            .stage(id, vec![prop(10.0 + 80.0 * id as f32)])
            .unwrap();
        arena.add(page).unwrap();
    }
    assert!(arena
        .add(stager.stage(0, vec![prop(1.0)]).unwrap())
        .is_err());
    assert!(arena.show(0).is_err());
    let mut list = DrawList::default();
    let owner = Owner {
        entity: hecs::World::new().spawn(()),
        palette_len: 0,
    };
    let mut view = along_x(None);
    gpu.upload().unwrap();
    let mut before = 0;
    let first = arena.frame(&list, vec![0]).unwrap();
    let again = arena.frame(&list, vec![1]).unwrap();
    assert!(Arc::ptr_eq(&first.snapshot, &again.snapshot));
    for frame in 0..=2000 {
        if frame % 2 == 1 {
            arena.hide(0).unwrap();
        } else if frame > 0 {
            arena.show(0).unwrap();
        }
        let props = arena.frame(&list, vec![0]).unwrap();
        if frame == 1 {
            assert_eq!(first.snapshot.count, 2);
            assert_eq!(props.snapshot.count, 1);
        }
        list.add(
            Some(owner),
            7,
            &mesh,
            DrawInstance::new(prop(200.0).matrix()),
        );
        let mut ring = list.finish();
        scene.instances = ring.instances().to_vec();
        scene.meshes = std::mem::take(&mut ring.meshes);
        view.camera_position.x = frame as f32 * 0.001;
        let views = std::slice::from_ref(&view);
        let draws = scene.record_with(views, Some(&props));
        assert_eq!(draws.blocks.len(), 1);
        let read = draws.read_back(&gpu, 1).unwrap();
        let levels: Vec<_> = read[0]
            .iter()
            .flat_map(|draw| {
                draw.instances
                    .iter()
                    .map(|&id| (id, draw.command.index_count))
            })
            .collect();
        let mut expected = Vec::new();
        if frame % 2 == 0 {
            expected.push((PROP | NEW, 12));
        }
        let history = if frame == 0 { NEW } else { 0 };
        expected.extend([(PROP | history | 64, 6), (0, 3)]);
        assert_eq!(levels, expected);
        if frame > 0 {
            assert_eq!(scene.instances[0].last, 0);
        }
        if frame == 0 {
            gpu.upload().unwrap();
            before = gpu.memory_allocator.live_bytes();
        }
    }
    assert_eq!(gpu.memory_allocator.live_bytes(), before);
}

#[test]
fn the_check_misses_a_page_that_is_not_drawn() {
    let Some(mut scene) = Scene::with(0, 0, 0) else {
        return;
    };
    let gpu = scene.gpu.clone();
    let mesh = mesh(&gpu);
    let counts = [&[1][..], &[1]];
    let mut arena =
        PropArena::new(gpu.geometry.clone(), &[(7, &mesh)], counts, Vec3::ZERO).unwrap();
    for (id, x) in [10.0, -10.0].into_iter().enumerate() {
        let page = arena.stager().stage(id, vec![prop(x)]).unwrap();
        arena.add(page).unwrap();
    }
    gpu.upload().unwrap();
    let views = [along_x(None)];
    for (id, is_seen) in [(1, true), (0, false)] {
        let frame = arena.frame(&DrawList::default(), vec![0]).unwrap();
        let mut draws = scene.record_with(&views, Some(&frame));
        assert!(scene.check(&draws, &views).is_ok());
        draws.blocks.clear();
        let error = scene.check(&draws, &views).err().map(|e| e.to_string());
        match error {
            Some(error) => assert!(is_seen && error.contains("wrong about prop 0"), "{error}"),
            None => assert!(!is_seen, "nobody sees the other one"),
        }
        arena.hide(1 - id).unwrap();
    }
}

fn five_views() -> Vec<CullView> {
    let mut camera = Camera3D::new(1920.0, 1080.0);
    camera.look_at(Vec3::new(-2800.0, -2800.0, 20.0), Vec3::ZERO);
    camera.far = 12_000.0;
    camera.fov = 60f32.to_radians();
    let sun = Vec3::new(0.48, 0.36, -0.8);
    let cascades = cascades_around(sun, Vec3::Z, camera.position, &ShadowSettings::default());
    cull_views(
        camera.view().clip_from_relative(),
        1080.0,
        camera.position,
        Some(&cascades),
    )
}

#[test]
fn props_at_the_edges_of_all_five_views() {
    let Some(mut scene) = Scene::with(0, 0, 0) else {
        return;
    };
    scene.cull.group_limit = 3;
    let gpu = scene.gpu.clone();
    let (a, b) = (mesh(&gpu), mesh(&gpu));
    let views = five_views();
    let offset = views[0].camera_position;
    // Wide enough even for the last cascade.
    let mut props = vec![Prop {
        size: 4.0,
        place: views[0].looks * 5.0,
        ..prop(0.0)
    }];
    for view in &views {
        for plane in view.frustum.planes() {
            let middle = if view.cascade_texel.is_some() {
                Vec3::ZERO
            } else {
                view.looks * 10.0
            };
            let edge = middle - plane.normal * plane.distance_to_point(middle);
            let half = plane.normal.abs().element_sum() * 0.5;
            for d in [-0.02, -0.003, 0.003, 0.02] {
                props.push(Prop {
                    place: edge + plane.normal * (d - half),
                    ..prop(0.0)
                });
            }
        }
    }
    let mut random = Random(31);
    for _ in 0..1024 {
        let distance = random.between(0.1, 1500.0);
        props.push(Prop {
            kind: random.below(2),
            place: views[0].looks * distance,
            size: random.between(0.1, 4.0),
            heading: Vec2::new(0.8, 0.6),
        });
    }
    let full = props.split_off(props.len() - 1024);
    let pages = [Vec::new(), props, full];
    let counts = pages.each_ref().map(|p| game_shared::props::counts(p, 2));
    let mut arena = PropArena::new(
        gpu.geometry.clone(),
        &[(3, &a), (1, &b)],
        counts.iter().map(Vec::as_slice),
        offset,
    )
    .unwrap();
    let stager = arena.stager();
    assert!(stager
        .stage(
            1,
            vec![
                Prop {
                    kind: 1,
                    ..prop(1.0)
                };
                pages[1].len()
            ]
        )
        .is_err());
    for (id, page) in pages.into_iter().enumerate() {
        arena.add(stager.stage(id, page).unwrap()).unwrap();
        gpu.upload().unwrap();
        for level in [None, Some(0), Some(1), Some(2), Some(3)] {
            let frame = arena.frame(&DrawList::forcing(level), vec![0, 0]).unwrap();
            let draws = scene.record_with(&views, Some(&frame));
            let seen = scene.check(&draws, &views).unwrap();
            for view in seen {
                assert_eq!(view.instances == 0, id == 0);
                if let Some(level) = level {
                    assert_eq!(view.triangles, view.instances * (4 - level as u32));
                }
            }
        }
    }
}

#[test]
#[ignore = "times a frame of the big world"]
fn time_prop_cull() {
    let Some(mut scene) = Scene::with(0, 0, 0) else {
        return;
    };
    let gpu = scene.gpu.clone();
    let views = five_views();
    let meshes: Vec<_> = (0..16).map(|_| mesh(&gpu)).collect();
    let kinds: Vec<_> = meshes.iter().enumerate().collect();
    let mut counts = vec![[0u32; 16]; 1025];
    counts[0][..8].fill(32768);
    for page in &mut counts[1..] {
        page[8..].fill(128);
    }
    let mut arena = PropArena::new(
        gpu.geometry.clone(),
        &kinds,
        counts.iter().map(|c| c.as_slice()),
        Vec3::ZERO,
    )
    .unwrap();
    let mut random = Random(61);
    let mut apply = Duration::ZERO;
    for id in 0..=41 {
        let props = (0..if id == 0 { 262144 } else { 1024 })
            .map(|i| {
                let (place, size, kind) = if id == 0 {
                    let x = (i / 512) as f32 * 16.0 - 4096.0;
                    let y = (i % 512) as f32 * 16.0 - 4096.0;
                    (Vec3::new(x, y, 0.0), random.between(2.0, 12.0), i % 8)
                } else {
                    let at = Vec3::new(
                        random.between(-800.0, 800.0),
                        random.between(-800.0, 800.0),
                        -20.0,
                    );
                    (
                        views[0].camera_position + at,
                        random.between(0.3, 1.0),
                        i % 8 + 8,
                    )
                };
                Prop {
                    kind,
                    place,
                    size,
                    heading: Vec2::new(0.6, 0.8),
                }
            })
            .collect();
        let staged = arena.stager().stage(id, props).unwrap();
        let _waiting = arena.frame(&DrawList::default(), vec![0; 16]).unwrap();
        let start = Instant::now();
        arena.add(staged).unwrap();
        if id > 0 {
            apply += start.elapsed();
        }
    }
    gpu.upload().unwrap();
    let frame = arena.frame(&DrawList::default(), vec![0; 16]).unwrap();
    assert_eq!(frame.snapshot.count, 304128);
    // The fastest of ten: others may use the machine, too.
    let mut cull = Duration::MAX;
    let mut check = Duration::MAX;
    for i in 0..11 {
        let start = Instant::now();
        let draws = scene.record_with(&views, Some(&frame));
        let culled = Instant::now();
        let seen = scene.check(&draws, &views).unwrap();
        if i == 0 {
            eprintln!(
                "instances {:?}",
                seen.iter().map(|s| s.instances).collect::<Vec<_>>()
            );
        } else {
            cull = cull.min(culled - start);
            check = check.min(culled.elapsed());
        }
    }
    eprintln!(
        "304128 props, five views: cull {:?}, check {:?}, add a page {:?}",
        cull,
        check,
        apply / 41
    );
}

#[test]
fn another_world_while_the_first_is_in_flight() {
    use crate::engine::rendering::common::gpu_context::lock_queue_submit;
    use vulkano::command_buffer::PrimaryCommandBufferAbstract;
    use vulkano::sync::GpuFuture;

    let Some(mut scene) = Scene::with(0, 0, 0) else {
        return;
    };
    let gpu = scene.gpu.clone();
    let mesh = mesh(&gpu);
    let views = [along_x(None)];
    scene
        .cull
        .slots
        .push(SlotBuffers::new(&gpu.memory_allocator, Size::LEAST).unwrap());
    let mut submit = |slot, x| {
        let mut world =
            PropArena::new(gpu.geometry.clone(), &[(7, &mesh)], [&[1][..]], Vec3::ZERO).unwrap();
        world
            .add(world.stager().stage(0, vec![prop(x)]).unwrap())
            .unwrap();
        gpu.upload().unwrap();
        let frame = world.frame(&DrawList::default(), vec![0]).unwrap();
        let (commands, draws) = scene.encode(slot, &views, Some(&frame));
        let commands = commands.build().unwrap();
        let _guard = lock_queue_submit();
        let fence = commands
            .execute(gpu.queue.clone())
            .unwrap()
            .then_signal_fence_and_flush()
            .unwrap();
        (fence, draws)
    };
    let old = submit(0, 10.0);
    let new = submit(1, 200.0);
    for ((fence, draws), indices) in [(old, 12), (new, 3)] {
        fence.wait(None).unwrap();
        assert_eq!(scene.check(&draws, &views).unwrap()[0].instances, 1);
        let read = draws.read_back(&gpu, 1).unwrap();
        let draw = read[0].last().unwrap();
        assert_eq!(draw.command.index_count, indices);
        assert_eq!(draw.instances, [PROP | NEW]);
    }
}
