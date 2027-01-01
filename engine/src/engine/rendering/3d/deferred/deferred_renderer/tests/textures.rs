//! Cooked textures as the materials show them.

use super::local_lights::{on_floor, reflected, ROUGHNESS};
use super::{front, some_entities, Stage, Thing, PLACE, SIZE};
use crate::engine::assets::texture::{cook, Holds, Texels};
use crate::engine::camera::Camera3D;
use crate::engine::rendering::common::TextureUploads;
use crate::engine::rendering::rendering_3d::material::Material;
use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::{Mat4, Vec3};
use image::{Rgba, RgbaImage};
use std::sync::Arc;
use vulkano::image::view::ImageView;

/// A picture as the editor shows it first, or cooked.
enum Shown<'a> {
    Plain(&'a RgbaImage, Holds),
    Cooked(Texels),
}

impl Shown<'_> {
    fn add(self, textures: &TextureUploads) -> Arc<ImageView> {
        let view = match self {
            Shown::Plain(picture, holds) => textures.add_picture(picture, holds),
            Shown::Cooked(texels) => textures.add(&texels),
        };
        view.expect("a texture")
    }
}

fn cooked(picture: &RgbaImage, holds: Holds) -> Shown<'static> {
    Shown::Cooked(cook(picture, holds).expect("cooked"))
}

impl Stage {
    /// Everything has this material from now on.
    pub(super) fn wear(&mut self, material: Material) {
        self.materials.insert("a", Some(material), Vec::new());
        self.materials.update().expect("a table");
        self.material = self.materials.index("a").expect("in the table");
    }

    /// Everything is as it was, but gets no light from the sky from now on: for a test of
    /// something else.
    pub(super) fn leave_out_indirect_light(&mut self) {
        let hidden = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255]));
        let hidden = self.gpu.textures.add_picture(&hidden, Holds::Data);
        self.wear(Material {
            ao: hidden.expect("a texture"),
            ..self.materials.fallback().clone()
        });
    }

    /// What is seen of a floor at [`PLACE`] whose texture is there `times` times.
    fn floor(&mut self, camera: &Camera3D, half: f32, times: f32) -> Vec<Vec3> {
        self.turned_floor(camera, half, times, Vec3::X)
    }

    /// The same with the texture's right along `tangent`, which is on the floor.
    fn turned_floor(
        &mut self,
        camera: &Camera3D,
        half: f32,
        times: f32,
        tangent: Vec3,
    ) -> Vec<Vec3> {
        let up = Vec3::Z.cross(tangent);
        let corner = |x: f32, y: f32| Vertex3D {
            position: [x * half, y * half, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [tangent, up].map(|along| (along.dot(Vec3::new(x, y, 0.0)) + 1.0) / 2.0 * times),
            tangent: tangent.extend(1.0).into(),
            ..Default::default()
        };
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let mesh = self.mesh(&corners.map(|(x, y)| corner(x, y)), &[0, 1, 2, 0, 2, 3]);
        let [entity] = some_entities();
        let floor = Thing {
            entity,
            mesh: &mesh,
            model: Mat4::from_translation(PLACE),
            palette: &[],
        };
        self.draw(&camera.view(), &[floor]);
        self.hdr()
    }
}

/// The normals of a ball that lies in a flat floor, as in its middle.
fn on_the_ball(x: f32, y: f32) -> Vec3 {
    let out = x * x + y * y;
    match out < 0.8 {
        true => Vec3::new(x, y, (1.0 - out).sqrt()),
        false => Vec3::Z,
    }
}

#[test]
fn a_normal_map_is_lit_as_the_formula_says() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    const TEXELS: u32 = 256;
    let ball = RgbaImage::from_fn(TEXELS, TEXELS, |x, y| {
        let [x, y] = [x, y].map(|at| (at as f32 + 0.5) / TEXELS as f32 * 2.0 - 1.0);
        let [x, y, z] = on_the_ball(x, y).to_array();
        let byte = |number: f32| ((number * 0.5 + 0.5) * 255.0).round() as u8;
        Rgba([byte(x), byte(y), byte(z), 255])
    });
    let to_light = Vec3::new(0.5, 0.3, 0.8).normalize();
    stage.light.directional_light_dir = (-to_light).into();
    let mut camera = front();
    camera.look_at(PLACE + Vec3::new(-3.0, 0.5, 7.0), PLACE);

    let mut off = |texture: Shown, right: Vec3| {
        let normal = texture.add(&stage.gpu.textures);
        let material = Material {
            normal,
            roughness_factor: ROUGHNESS,
            metallic_factor: 0.0,
            ..stage.materials.fallback().clone()
        };
        stage.wear(material);
        let seen = stage.turned_floor(&camera, 2.0, 1.0, right);
        let (mut sum, mut worst, mut count) = (0.0, 0.0f32, 0);
        for (pixel, seen) in seen.into_iter().enumerate() {
            let point = on_floor(&camera, PLACE.z, pixel);
            let at = (camera.position + point - PLACE) / 2.0;
            // Not at the edge of the ball, where two normals are mixed.
            let out = at.x * at.x + at.y * at.y;
            if at.abs().max_element() > 0.95 || (out - 0.8).abs() < 0.05 {
                continue;
            }
            let normal = on_the_ball(at.x, at.y);
            let expected = reflected(normal, -point.normalize(), to_light);
            let off = (seen.x - expected).abs();
            sum += off;
            worst = worst.max(off);
            count += 1;
        }
        assert!(count > 5000, "{count} pixels");
        (sum / count as f32, worst)
    };

    // The ball is as round when the texture is turned, if its normals turn along.
    let turned = off(cooked(&ball, Holds::Normal), Vec3::Y);
    let cooked = off(cooked(&ball, Holds::Normal), Vec3::X);
    let plain = off(Shown::Plain(&ball, Holds::Normal), Vec3::X);
    let as_color = off(Shown::Plain(&ball, Holds::Color), Vec3::X);
    eprintln!(
        "off by, on average and at most: {cooked:?}, turned {turned:?}, not cooked {plain:?}, as a color {as_color:?}"
    );
    for (average, worst) in [cooked, turned, plain] {
        assert!(average < 0.004 && worst < 0.04, "{average}, {worst}");
    }
    assert!(as_color.0 > 0.02, "{as_color:?} would pass too");
}

/// Black and white stripes, seen from so far that many are in one pixel. Its size
/// is no power of two, nor in whole blocks. The stripes run away from the camera:
/// straight ahead, the samples of the anisotropic filter are then all on one stripe.
/// On squares, some GPUs make most of the average from them without a mip.
#[test]
fn far_away_a_texture_is_its_average() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let board = RgbaImage::from_fn(102, 58, |_, y| match y % 2 {
        0 => Rgba([0, 0, 0, 255]),
        _ => Rgba([255; 4]),
    });
    let mut camera = front();
    camera.look_at(PLACE + Vec3::new(-60.0, 0.0, 12.0), PLACE);
    let mut seen = |texture: Shown, data: bool| {
        let texture = texture.add(&stage.gpu.textures);
        let fallback = stage.materials.fallback().clone();
        let material = match data {
            true => Material {
                metallic_roughness: texture,
                metallic_factor: 1.0,
                roughness_factor: 1.0,
                ..fallback
            },
            false => Material {
                albedo: texture,
                metallic_factor: 0.0,
                ..fallback
            },
        };
        stage.wear(material);
        stage.floor(&camera, 40.0, 40.0)
    };
    let even = |byte| RgbaImage::from_pixel(4, 4, Rgba([byte, byte, byte, 255]));
    let apart = |a: &[Vec3], b: &[Vec3]| {
        let pixels = a.iter().zip(b);
        let apart = pixels.map(|(a, b)| (*a - *b).abs().max_element());
        apart.fold(0.0, f32::max) / b.iter().map(|b| b.max_element()).fold(0.0, f32::max)
    };
    // Half the light is the byte 188 of a color, and 128 of data.
    for (holds, byte) in [(Holds::Color, 188), (Holds::Data, 128)] {
        let data = holds == Holds::Data;
        let expected = seen(Shown::Plain(&even(byte), holds), data);
        let lit = expected
            .iter()
            .filter(|pixel| **pixel != Vec3::ZERO)
            .count();
        assert!(lit > (SIZE[0] * SIZE[1] / 10) as usize, "{lit} pixels");
        let plain = seen(Shown::Plain(&board, holds), data);
        let plain = apart(&plain, &expected);
        let cooked = apart(&seen(cooked(&board, holds), data), &expected);
        eprintln!("{holds:?}: cooked {cooked}, not cooked {plain}");
        assert!(cooked < 0.02, "{holds:?}: {cooked}");
        assert!(plain > 0.2, "{holds:?}: {plain} would pass too");
    }
}
