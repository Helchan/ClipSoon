//! PNG helpers: dimensions, decode and cached thumbnails.

use std::path::{Path, PathBuf};

/// Pixel dimensions of a PNG file, read from its IHDR chunk.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some((width, height))
}

#[derive(Clone, Debug)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decode a PNG into tightly packed RGBA8 pixels.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let decoder = png::Decoder::new(bytes);
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("剪贴板图片无法解码：{error}"))?;
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| format!("剪贴板图片无法解码：{error}"))?;
    let width = info.width;
    let height = info.height;
    if width == 0 || height == 0 {
        return Err("剪贴板图片尺寸不合法".into());
    }
    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for chunk in buffer[..info.buffer_size()].chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for value in &buffer[..info.buffer_size()] {
                rgba.extend_from_slice(&[*value, *value, *value, 255]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for chunk in buffer[..info.buffer_size()].chunks_exact(2) {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            rgba
        }
        other => return Err(format!("不支持的图片颜色类型：{other:?}")),
    };
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

/// Encode an RGBA buffer back to PNG bytes.
pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| format!("图片无法转换为 PNG：{error}"))?;
        writer
            .write_image_data(&image.pixels)
            .map_err(|error| format!("图片无法转换为 PNG：{error}"))?;
    }
    Ok(bytes)
}

/// RFC 4648 base64 with padding, used for `data:` URLs over IPC.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Nearest-neighbour downscale; only shrinks, never enlarges.
pub fn downscale(image: &RgbaImage, max_edge: u32) -> RgbaImage {
    if image.width <= max_edge && image.height <= max_edge {
        return image.clone();
    }
    let scale = max_edge as f64 / image.width.max(image.height) as f64;
    let width = ((image.width as f64 * scale).round() as u32).max(1);
    let height = ((image.height as f64 * scale).round() as u32).max(1);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        // Box-average the source rows covered by one destination row.
        let y0 = (y as u64 * image.height as u64 / height as u64) as u32;
        let y1 = (((y + 1) as u64 * image.height as u64 / height as u64) as u32).max(y0 + 1);
        for x in 0..width {
            let x0 = (x as u64 * image.width as u64 / width as u64) as u32;
            let x1 = (((x + 1) as u64 * image.width as u64 / width as u64) as u32).max(x0 + 1);
            let mut sums = [0u32; 4];
            let mut count = 0u32;
            for sy in y0..y1.min(image.height) {
                for sx in x0..x1.min(image.width) {
                    let index = ((sy * image.width + sx) * 4) as usize;
                    for (slot, value) in sums.iter_mut().zip(&image.pixels[index..index + 4]) {
                        *slot += *value as u32;
                    }
                    count += 1;
                }
            }
            let count = count.max(1);
            for channel in sums {
                pixels.push((channel / count) as u8);
            }
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// Build (or reuse) a downscaled PNG for `source` whose longest edge is `max_edge`.
///
/// The same helper serves list thumbnails (32–64 px) and preview images
/// (up to 2400 px); results are cached on disk by content name + edge.
pub fn scaled_png_for(source: &Path, max_edge: u32, cache_dir: &Path) -> Result<PathBuf, String> {
    let target_px = max_edge.clamp(16, 2400);
    let stem = source
        .file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());
    let cached = cache_dir.join(format!("{stem}-{target_px}.png"));
    if cached.is_file() {
        return Ok(cached);
    }
    let bytes = std::fs::read(source).map_err(|error| format!("无法读取图片：{error}"))?;
    let image = decode_png(&bytes)?;
    let scaled = downscale(&image, target_px);
    let encoded = encode_png(&scaled)?;
    std::fs::create_dir_all(cache_dir).map_err(|error| format!("无法创建缩略图目录：{error}"))?;
    let temporary = cache_dir.join(format!(".{stem}-{target_px}.tmp"));
    std::fs::write(&temporary, encoded).map_err(|error| format!("无法写入缩略图：{error}"))?;
    std::fs::rename(&temporary, &cached).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("无法保存缩略图：{error}")
    })?;
    Ok(cached)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage {
            width,
            height,
            pixels: vec![128; (width * height * 4) as usize],
        };
        encode_png(&image).unwrap()
    }

    #[test]
    fn reads_dimensions_from_header() {
        let png = sample(7, 5);
        assert_eq!(png_dimensions(&png), Some((7, 5)));
        assert_eq!(png_dimensions(b"not a png"), None);
    }

    #[test]
    fn decodes_and_reencodes_round_trip() {
        let png = sample(4, 3);
        let image = decode_png(&png).unwrap();
        assert_eq!((image.width, image.height), (4, 3));
        assert_eq!(image.pixels.len(), 4 * 3 * 4);
        let encoded = encode_png(&image).unwrap();
        assert_eq!(png_dimensions(&encoded), Some((4, 3)));
    }

    #[test]
    fn downscale_preserves_aspect_and_never_enlarges() {
        let png = sample(120, 60);
        let image = decode_png(&png).unwrap();
        let scaled = downscale(&image, 30);
        assert_eq!((scaled.width, scaled.height), (30, 15));
        let untouched = downscale(&image, 500);
        assert_eq!((untouched.width, untouched.height), (120, 60));
    }

    #[test]
    fn thumbnails_are_cached_on_disk() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("clip.png");
        std::fs::write(&source, sample(200, 100)).unwrap();
        let cache = directory.path().join("thumb");
        let first = scaled_png_for(&source, 64, &cache).unwrap();
        assert!(first.is_file());
        let modified = std::fs::metadata(&first).unwrap().modified().unwrap();
        let second = scaled_png_for(&source, 64, &cache).unwrap();
        assert_eq!(first, second);
        assert_eq!(
            modified,
            std::fs::metadata(&second).unwrap().modified().unwrap()
        );
        let bytes = std::fs::read(&second).unwrap();
        assert_eq!(png_dimensions(&bytes), Some((64, 32)));
    }
}

#[cfg(test)]
mod base64_tests {
    use super::base64_encode;

    #[test]
    fn base64_matches_rfc4648_examples() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(&[0, 255, 128]), "AP+A");
    }
}
