use image::{DynamicImage, ImageFormat, GenericImageView};
use std::io::Cursor;
use serde::{Deserialize, Serialize};
use base64::{Engine as _, engine::general_purpose};
use fast_image_resize as fr;

#[derive(Debug, Deserialize, Serialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Jpeg,
    Png,
    Webp,
    Gif,
    Bmp,
    Tiff,
}

impl OutputFormat {
    pub fn to_image_format(&self) -> ImageFormat {
        match self {
            OutputFormat::Jpeg => ImageFormat::Jpeg,
            OutputFormat::Png => ImageFormat::Png,
            OutputFormat::Webp => ImageFormat::WebP,
            OutputFormat::Gif => ImageFormat::Gif,
            OutputFormat::Bmp => ImageFormat::Bmp,
            OutputFormat::Tiff => ImageFormat::Tiff,
        }
    }

    pub fn mime_type(&self) -> &'static str {
        match self {
            OutputFormat::Jpeg => "image/jpeg",
            OutputFormat::Png => "image/png",
            OutputFormat::Webp => "image/webp",
            OutputFormat::Gif => "image/gif",
            OutputFormat::Bmp => "image/bmp",
            OutputFormat::Tiff => "image/tiff",
        }
    }
}

pub struct ConversionOptions {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub format: OutputFormat,
    pub quality: u8,
}

pub fn process_image(img: DynamicImage, options: ConversionOptions) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    let (src_width, src_height) = img.dimensions();
    
    // Calculate new dimensions
    let (dst_width, dst_height) = match (options.width, options.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let h = (src_height as f64 * (w as f64 / src_width as f64)) as u32;
            (w, h)
        }
        (None, Some(h)) => {
            let w = (src_width as f64 * (h as f64 / src_height as f64)) as u32;
            (w, h)
        }
        (None, None) => (src_width, src_height),
    };

    let (final_img_bytes, final_width, final_height) = if dst_width != src_width || dst_height != src_height {
        let resize_start = std::time::Instant::now();
        // Use fast_image_resize
        let rgba8 = img.into_rgba8();
        let src_image = fr::images::Image::from_vec_u8(
            src_width,
            src_height,
            rgba8.into_raw(),
            fr::PixelType::U8x4,
        )?;

        let mut dst_image = fr::images::Image::new(
            dst_width,
            dst_height,
            fr::PixelType::U8x4,
        );

        let mut resizer = fr::Resizer::new();
        resizer.resize(&src_image, &mut dst_image, None)?;

        tracing::debug!("Image resized in {:?}", resize_start.elapsed());
        (dst_image.into_vec(), dst_width, dst_height)
    } else {
        (img.to_rgba8().into_raw(), src_width, src_height)
    };

    let mut buffer = Vec::new();
    match options.format {
        OutputFormat::Webp => {
            let encode_start = std::time::Instant::now();
            let encoder = webp::Encoder::from_rgba(&final_img_bytes, final_width, final_height);
            let memory = encoder.encode(options.quality as f32);
            buffer.extend_from_slice(&memory);
            tracing::debug!("WebP encoded in {:?}", encode_start.elapsed());
        }
        OutputFormat::Jpeg => {
            let encode_start = std::time::Instant::now();
            let mut cursor = Cursor::new(&mut buffer);
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, options.quality);
            // Convert RGBA to RGB by blending with a white background
            let rgb8 = rgba_to_rgb_with_white_bg(&final_img_bytes);
            encoder.encode(&rgb8, final_width, final_height, image::ExtendedColorType::Rgb8)?;
            tracing::debug!("JPEG encoded in {:?}", encode_start.elapsed());
        }
        OutputFormat::Bmp => {
            let encode_start = std::time::Instant::now();
            let mut cursor = Cursor::new(&mut buffer);
            // Convert RGBA to RGB by blending with a white background
            let rgb8 = rgba_to_rgb_with_white_bg(&final_img_bytes);
            image::write_buffer_with_format(
                &mut cursor,
                &rgb8,
                final_width,
                final_height,
                image::ExtendedColorType::Rgb8,
                image::ImageFormat::Bmp,
            )?;
            tracing::debug!("BMP encoded in {:?}", encode_start.elapsed());
        }
        _ => {
            let encode_start = std::time::Instant::now();
            let mut cursor = Cursor::new(&mut buffer);
            image::write_buffer_with_format(
                &mut cursor,
                &final_img_bytes,
                final_width,
                final_height,
                image::ExtendedColorType::Rgba8,
                options.format.to_image_format(),
            )?;
            tracing::debug!("{:?} encoded in {:?}", options.format, encode_start.elapsed());
        }
    }

    Ok((buffer, final_width, final_height))
}

fn rgba_to_rgb_with_white_bg(rgba8: &[u8]) -> Vec<u8> {
    let mut rgb8 = Vec::with_capacity(rgba8.len() / 4 * 3);
    for rgba in rgba8.chunks_exact(4) {
        let r = rgba[0] as f32;
        let g = rgba[1] as f32;
        let b = rgba[2] as f32;
        let a = rgba[3] as f32 / 255.0;

        // Blend with white (255, 255, 255)
        let r_out = (r * a + 255.0 * (1.0 - a)) as u8;
        let g_out = (g * a + 255.0 * (1.0 - a)) as u8;
        let b_out = (b * a + 255.0 * (1.0 - a)) as u8;

        rgb8.push(r_out);
        rgb8.push(g_out);
        rgb8.push(b_out);
    }
    rgb8
}

pub fn encode_to_base64(data: &[u8], format: OutputFormat) -> String {
    let base64_data = general_purpose::STANDARD.encode(data);
    format!("data:{};base64,{}", format.mime_type(), base64_data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    #[test]
    fn test_process_image_to_jpeg() {
        let img = DynamicImage::new_rgba8(10, 10);
        let options = ConversionOptions {
            width: None,
            height: None,
            format: OutputFormat::Jpeg,
            quality: 80,
        };

        let (data, width, height) = process_image(img, options).expect("Failed to convert RGBA8 to JPEG");
        assert_eq!(width, 10);
        assert_eq!(height, 10);
        assert!(!data.is_empty());
    }

    #[test]
    fn test_process_image_to_bmp() {
        let img = DynamicImage::new_rgba8(10, 10);
        let options = ConversionOptions {
            width: None,
            height: None,
            format: OutputFormat::Bmp,
            quality: 80,
        };

        let (data, width, height) = process_image(img, options).expect("Failed to convert RGBA8 to BMP");
        assert_eq!(width, 10);
        assert_eq!(height, 10);
        assert!(!data.is_empty());
    }

    #[test]
    fn test_process_image_transparency_to_jpeg() {
        // Create a fully transparent 1x1 image
        let mut img = DynamicImage::new_rgba8(1, 1);
        img.as_mut_rgba8().unwrap().put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));

        let options = ConversionOptions {
            width: None,
            height: None,
            format: OutputFormat::Jpeg,
            quality: 100,
        };

        let (data, _width, _height) = process_image(img, options).expect("Failed to convert transparent RGBA8 to JPEG");
        
        // Decode the resulting JPEG to check the color
        let decoded = image::load_from_memory_with_format(&data, image::ImageFormat::Jpeg)
            .expect("Failed to decode resulting JPEG");
        let rgb = decoded.to_rgb8();
        let pixel = rgb.get_pixel(0, 0);
        
        // It should be white (255, 255, 255) because of blending with white background
        // Allow for minor variations due to JPEG compression even at quality 100
        assert!(pixel[0] > 250, "Red channel should be near 255, got {}", pixel[0]);
        assert!(pixel[1] > 250, "Green channel should be near 255, got {}", pixel[1]);
        assert!(pixel[2] > 250, "Blue channel should be near 255, got {}", pixel[2]);
    }

    #[test]
    fn test_encode_base64() {
        let data = b"hello";
        let encoded = encode_to_base64(data, OutputFormat::Png);
        assert!(encoded.contains("data:image/png;base64,"));
    }
}
