//! Writing captured frames to disk (headless runs).

use crate::engine::rendering::frame_packet::CapturedFrame;
use std::path::Path;

/// Writes `frame` as an RGBA8 PNG. The same pixels always give the same file.
pub fn write_png(path: &Path, frame: &CapturedFrame) -> image::ImageResult<()> {
    image::save_buffer(
        path,
        &frame.rgba,
        frame.size[0],
        frame.size[1],
        image::ExtendedColorType::Rgba8,
    )
}
