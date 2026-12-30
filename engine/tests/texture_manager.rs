//! In a program of its own, for the textures are read from the content folder that the
//! whole program is on.

use rust_engine::engine::assets::asset_source;
use rust_engine::engine::assets::texture::Holds;
use rust_engine::engine::assets::texture_manager::{Finished, TextureManager};
use rust_engine::engine::rendering::common::gpu_context::skip_device_test;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vulkano::format::Format;

fn wait_for_one(textures: &TextureManager) -> Finished {
    let start = Instant::now();
    loop {
        let mut finished = textures.finished();
        assert!(finished.len() < 2, "one picture");
        if let Some(finished) = finished.pop() {
            return finished;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "never cooked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_picture_is_shown_as_it_is_until_it_is_cooked() {
    let renderer = match rust_engine::Renderer::new_headless([64, 48], false) {
        Ok(renderer) => renderer,
        Err(e) => return skip_device_test(e),
    };
    let project = std::env::temp_dir().join(format!("crusty_textures_{}", std::process::id()));
    let content = project.join("content");
    std::fs::create_dir_all(content.join("walls")).expect("created");
    let file = content.join("walls/brick.png");
    let paint = |size| {
        let picture = image::RgbaImage::from_pixel(size, size, image::Rgba([200, 90, 40, 255]));
        picture.save(&file).expect("saved");
    };
    paint(16);
    asset_source::init_filesystem(content.clone());
    let mut textures = TextureManager::new(renderer.gpu.textures.clone());
    textures.cook_in_the_background().expect("threads");

    let load = |textures: &TextureManager| {
        let view = textures.load("walls\\brick.png", Holds::Color);
        view.expect("a picture")
    };
    let first = load(&textures);
    assert_eq!(first.format(), Format::R8G8B8A8_SRGB);
    let finished = wait_for_one(&textures);
    assert_eq!(finished.path, "walls/brick.png");
    let cooked = finished.result.expect("cooked");
    assert!(Arc::ptr_eq(&load(&textures), &cooked));
    assert_eq!(cooked.format(), Format::BC7_SRGB_BLOCK);
    assert_eq!(cooked.image().mip_levels(), 5);

    // What was there stays until the last of the changes is cooked.
    for size in [32, 8] {
        paint(size);
        textures.picture_changed("walls/brick.png");
        assert!(Arc::ptr_eq(&load(&textures), &cooked));
    }
    let changed = wait_for_one(&textures).result.expect("cooked");
    assert!(Arc::ptr_eq(&load(&textures), &changed));
    assert_eq!(changed.image().extent(), [8, 8, 1]);

    // And if it cannot be, it stays.
    std::fs::write(&file, "half a picture").expect("written");
    textures.picture_changed("walls/brick.png");
    assert!(wait_for_one(&textures).result.is_err());
    assert!(Arc::ptr_eq(&load(&textures), &changed));

    // Nobody shows it any more when it is cooked.
    paint(16);
    textures.picture_changed("walls/brick.png");
    drop((first, cooked, changed));
    assert_eq!(textures.cache_size(), 0);
    let until = Instant::now() + Duration::from_secs(60);
    while textures.is_cooking() {
        assert!(textures.finished().is_empty(), "nobody shows it");
        assert!(Instant::now() < until, "never cooked");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(textures.cache_size(), 0);

    // Without threads it is cooked first, once for each thing it holds.
    paint(16);
    let textures = TextureManager::new(renderer.gpu.textures.clone());
    assert_eq!(load(&textures).format(), Format::BC7_SRGB_BLOCK);
    let normal = textures.load("walls/brick.png", Holds::Normal);
    assert_eq!(normal.expect("cooked").format(), Format::BC5_UNORM_BLOCK);
    assert!(textures.load("walls/gone.png", Holds::Color).is_err());
    assert_eq!(textures.cache_size(), 0, "nobody has one");
    let kept = load(&textures);
    assert!(Arc::ptr_eq(&kept, &load(&textures)));
    assert_eq!(textures.cache_size(), 1);
    renderer.gpu.upload().expect("copied");
    std::fs::remove_dir_all(&project).expect("removed");
}
