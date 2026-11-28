//! Persona pictures: always stored as a square PNG of `SIZE` pixels, so every UI shows them the same way (Android
//! can't draw SVG, and a phone photo is far bigger than an avatar needs).

use std::io::Cursor;

use image::imageops::FilterType;

pub const SIZE: u32 = 256;

#[derive(Debug, thiserror::Error)]
pub enum AvatarError {
    #[error("that picture can't be read (PNG, JPEG or WebP): {0}")]
    Image(String),
    #[error("the drawing can't be read: {0}")]
    Svg(String),
}

/// Draws an SVG (the gallery's faces) into a PNG avatar.
pub fn from_svg(svg: &str) -> Result<Vec<u8>, AvatarError> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).map_err(|e| AvatarError::Svg(e.to_string()))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(SIZE, SIZE).ok_or_else(|| AvatarError::Svg("empty size".into()))?;
    let size = tree.size();
    let scale = SIZE as f32 / size.width().max(size.height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| AvatarError::Svg(e.to_string()))
}

/// Turns a picture (PNG, JPEG, WebP) into an avatar: the centre square, scaled to `SIZE`.
pub fn from_image(bytes: &[u8]) -> Result<Vec<u8>, AvatarError> {
    let img = image::load_from_memory(bytes).map_err(|e| AvatarError::Image(e.to_string()))?;
    let side = img.width().min(img.height());
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let avatar = square.resize_exact(SIZE, SIZE, FilterType::Lanczos3);
    let mut png = Vec::new();
    avatar.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| AvatarError::Image(e.to_string()))?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dimensions(png: &[u8]) -> (u32, u32) {
        let img = image::load_from_memory(png).unwrap();
        (img.width(), img.height())
    }

    #[test]
    fn svg_becomes_a_square_png() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="30" fill="#f00"/></svg>"##;
        let png = from_svg(svg).unwrap();
        assert_eq!(dimensions(&png), (SIZE, SIZE));
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(SIZE / 2, SIZE / 2).0, [255, 0, 0, 255], "drawn at full size");
        assert!(from_svg("not svg").is_err());
    }

    #[test]
    fn a_wide_photo_is_cropped_to_its_centre() {
        // 300 x 100: left third blue, middle green, right red.
        let img = image::RgbImage::from_fn(300, 100, |x, _| match x {
            0..100 => image::Rgb([0, 0, 255]),
            100..200 => image::Rgb([0, 255, 0]),
            _ => image::Rgb([255, 0, 0]),
        });
        let mut jpeg = Vec::new();
        img.write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Png).unwrap();
        let png = from_image(&jpeg).unwrap();
        assert_eq!(dimensions(&png), (SIZE, SIZE));
        let out = image::load_from_memory(&png).unwrap().to_rgb8();
        let centre = out.get_pixel(SIZE / 2, SIZE / 2).0;
        assert!(centre[1] > 200 && centre[0] < 50 && centre[2] < 50, "the green middle: {centre:?}");
        assert!(from_image(b"not a picture").is_err());
    }
}
