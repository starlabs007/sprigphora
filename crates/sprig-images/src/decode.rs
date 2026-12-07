//! Decode image bytes with limits (#59).
//!
//! The decoders are pure Rust (the `image` crate), so a malformed image
//! cannot run code through a memory bug, as it can in C decoders. The
//! limits stop the other attacks:
//!
//! - A small file can declare a very large image (a "decompression bomb").
//!   The size is read from the header and checked before the pixels are
//!   decoded.
//! - An animation can have very many frames: the frame count and the total
//!   size of all frames have limits.
//! - A decoder can panic on bad input: [`decode`] catches the panic and
//!   returns [`DecodeError::Panicked`].
//! - A decoder can give an error on each call for a broken animation: the
//!   first error stops the decode.
//!
//! After the decode, an image with a side over [`MAX_DISPLAY_SIDE`] is
//! made smaller. The preview never shows it wider than the pane, so the
//! extra pixels only cost memory: once in RAM and once more as a GPU
//! texture (#96: two maps of 58 and 73 MP took about 1 GB).

use std::{
    io::Cursor,
    panic::{AssertUnwindSafe, catch_unwind},
};

use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, Rgba,
    codecs::{
        bmp::BmpDecoder, gif::GifDecoder, ico::IcoDecoder, jpeg::JpegDecoder, png::PngDecoder,
        tiff::TiffDecoder, webp::WebPDecoder,
    },
    imageops,
};

/// Most pixels in one image or one animation frame: 100 megapixels (owner
/// decision on #59).
pub const MAX_PIXELS: u64 = 100_000_000;

/// Most pixels on one side of an image: the largest texture that Apple
/// GPUs take (Metal: 16,384). A larger image cannot be drawn.
pub const MAX_SIDE: u32 = 16_384;

/// Most frames in one animation (owner decision on #59).
pub const MAX_FRAMES: usize = 300;

/// Most pixels on one side of a decoded image: a larger image is made
/// smaller to fit, with the same aspect ratio. Not a safety limit (that is
/// [`MAX_PIXELS`]), a memory limit: the preview pane is narrower than the
/// screen, and the widest Mac screen (5K, Retina) is 5,120 pixels wide, so
/// 4,096 pixels stay sharp in a pane.
pub const MAX_DISPLAY_SIDE: u32 = 4_096;

/// Bytes per pixel of a decoded image (8-bit RGBA).
pub const BYTES_PER_PIXEL: u64 = 4;

/// Most bytes of all decoded frames of one image together: one image of
/// [`MAX_PIXELS`]. An animation of many frames must be smaller.
pub const MAX_DECODED_BYTES: u64 = MAX_PIXELS * BYTES_PER_PIXEL;

/// The image formats that [`decode`] knows. [`DecodeLimits::formats`] says
/// which of them one decode takes. SVG is not one of them: an SVG file can
/// need a lot of CPU and memory, and it can point to other files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// PNG. An animated PNG shows its first frame.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF, also animated.
    Gif,
    /// WebP, also animated.
    WebP,
    /// BMP. Local files only.
    Bmp,
    /// ICO (the largest image in the file). Local files only.
    Ico,
    /// TIFF (the first image in the file). Local files only.
    Tiff,
}

/// The formats of remote images (owner decision on #59): the formats of
/// the web.
pub const REMOTE_FORMATS: &[Format] = &[Format::Png, Format::Jpeg, Format::Gif, Format::WebP];

/// The formats of local images: the remote ones, and the other formats
/// that gpui showed before #59, so a local image that showed still shows
/// (#96 review). The same limits apply.
pub const LOCAL_FORMATS: &[Format] = &[
    Format::Png,
    Format::Jpeg,
    Format::Gif,
    Format::WebP,
    Format::Bmp,
    Format::Ico,
    Format::Tiff,
];

/// The limits of [`decode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    /// The formats that the decode takes.
    pub formats: &'static [Format],
    /// Most pixels in the image or in one frame.
    pub max_pixels: u64,
    /// Most pixels on one side.
    pub max_side: u32,
    /// Most frames in an animation.
    pub max_frames: usize,
    /// Most bytes of all decoded frames together.
    pub max_decoded_bytes: u64,
    /// Most pixels on one side after the decode: larger images are made
    /// smaller.
    pub max_display_side: u32,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            formats: REMOTE_FORMATS,
            max_pixels: MAX_PIXELS,
            max_side: MAX_SIDE,
            max_frames: MAX_FRAMES,
            max_decoded_bytes: MAX_DECODED_BYTES,
            max_display_side: MAX_DISPLAY_SIDE,
        }
    }
}

/// Why an image did not decode.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    /// The bytes are not in one of the formats of [`DecodeLimits::formats`].
    #[error("not an image format that the preview shows")]
    UnsupportedFormat,
    /// The image is larger than the limits.
    #[error("the image is too large: {width} × {height} pixels")]
    TooLarge {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// The animation has more frames than the limit.
    #[error("the animation has more than {0} frames")]
    TooManyFrames(usize),
    /// The frames of the animation together are larger than the limit.
    #[error("the animation is too large")]
    AnimationTooLarge,
    /// The decoder found an error in the data.
    #[error("the image is not valid: {0}")]
    Invalid(String),
    /// The decoder panicked on the data.
    #[error("the image decoder failed")]
    Panicked,
}

impl From<image::ImageError> for DecodeError {
    fn from(err: image::ImageError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// The format of `bytes`, from their first bytes (the "magic number"), or
/// `None` if it is not one of the formats in [`Format`].
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    match image::guess_format(bytes).ok()? {
        ImageFormat::Png => Some(Format::Png),
        ImageFormat::Jpeg => Some(Format::Jpeg),
        ImageFormat::Gif => Some(Format::Gif),
        ImageFormat::WebP => Some(Format::WebP),
        ImageFormat::Bmp => Some(Format::Bmp),
        ImageFormat::Ico => Some(Format::Ico),
        ImageFormat::Tiff => Some(Format::Tiff),
        _ => None,
    }
}

/// Decode `bytes` into frames: one frame for a still image, more for an
/// animation. The pixels are in BGRA order (the order that the gpui
/// renderer wants). CPU work: call it on a background thread.
pub fn decode(bytes: &[u8], limits: &DecodeLimits) -> Result<Vec<Frame>, DecodeError> {
    let format = sniff(bytes)
        .filter(|format| limits.formats.contains(format))
        .ok_or(DecodeError::UnsupportedFormat)?;
    // The decoders are safe Rust, but a bug can still panic. The data is
    // local to this call, so nothing is left half changed.
    match catch_unwind(AssertUnwindSafe(|| decode_format(bytes, format, limits))) {
        Ok(result) => result,
        Err(_) => {
            tracing::warn!("image decoder panicked ({format:?})");
            Err(DecodeError::Panicked)
        }
    }
}

fn decode_format(
    bytes: &[u8],
    format: Format,
    limits: &DecodeLimits,
) -> Result<Vec<Frame>, DecodeError> {
    let cursor = Cursor::new(bytes);
    match format {
        Format::Png => still(PngDecoder::new(cursor)?, limits),
        Format::Jpeg => still(JpegDecoder::new(cursor)?, limits),
        Format::Bmp => still(BmpDecoder::new(cursor)?, limits),
        Format::Ico => still(IcoDecoder::new(cursor)?, limits),
        Format::Tiff => still(TiffDecoder::new(cursor)?, limits),
        Format::Gif => {
            let mut decoder = GifDecoder::new(cursor)?;
            check_size(&mut decoder, limits)?;
            frames(decoder, limits)
        }
        Format::WebP => {
            let mut decoder = WebPDecoder::new(cursor)?;
            check_size(&mut decoder, limits)?;
            if decoder.has_animation() {
                // Clear, as gpui does: frames show what is behind them.
                decoder.set_background_color(Rgba([0, 0, 0, 0]))?;
                frames(decoder, limits)
            } else {
                still(decoder, limits)
            }
        }
    }
}

/// Check the size in the header against `limits`, and give the decoder an
/// allocation limit too.
fn check_size(decoder: &mut impl ImageDecoder, limits: &DecodeLimits) -> Result<(), DecodeError> {
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if width > limits.max_side || height > limits.max_side || pixels > limits.max_pixels {
        return Err(DecodeError::TooLarge { width, height });
    }
    let mut decoder_limits = image::Limits::default();
    decoder_limits.max_image_width = Some(limits.max_side);
    decoder_limits.max_image_height = Some(limits.max_side);
    decoder_limits.max_alloc = Some(limits.max_decoded_bytes);
    decoder.set_limits(decoder_limits)?;
    Ok(())
}

fn still(mut decoder: impl ImageDecoder, limits: &DecodeLimits) -> Result<Vec<Frame>, DecodeError> {
    check_size(&mut decoder, limits)?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    // Smaller first, then RGBA: the RGBA copy is then of the small image.
    if let Some((width, height)) =
        display_size(image.width(), image.height(), limits.max_display_side)
    {
        image = if image.color().has_alpha() {
            DynamicImage::ImageRgba8(smaller_rgba(image.into_rgba8(), width, height))
        } else {
            image.thumbnail_exact(width, height)
        };
    }
    let mut image = image.into_rgba8();
    to_bgra(&mut image);
    Ok(vec![Frame::new(image)])
}

/// The size to which an image of `width` × `height` is made smaller to fit
/// `max_side`, with the same aspect ratio, or `None` if it fits.
fn display_size(width: u32, height: u32, max_side: u32) -> Option<(u32, u32)> {
    let longest = width.max(height);
    if longest <= max_side {
        return None;
    }
    let scale = |side: u32| {
        let scaled = u64::from(side) * u64::from(max_side) / u64::from(longest);
        // At least 1 pixel; at most `max_side`, so it fits in a `u32`.
        scaled.clamp(1, u64::from(max_side)) as u32
    };
    Some((scale(width), scale(height)))
}

/// `frame` made smaller to `width` × `height`; its place in the
/// animation and its delay stay.
fn smaller_frame(frame: Frame, width: u32, height: u32) -> Frame {
    let (old_width, old_height) = frame.buffer().dimensions();
    let scale_x = |x: u32| (u64::from(x) * u64::from(width) / u64::from(old_width)) as u32;
    let scale_y = |y: u32| (u64::from(y) * u64::from(height) / u64::from(old_height)) as u32;
    let (left, top, delay) = (scale_x(frame.left()), scale_y(frame.top()), frame.delay());
    Frame::from_parts(
        smaller_rgba(frame.into_buffer(), width, height),
        left,
        top,
        delay,
    )
}

/// `image` made smaller to `width` × `height`. The pixels are averaged with
/// premultiplied alpha: else the color of clear pixels (often black) gets
/// into the edges of a shape as a dark fringe (#96 review).
fn smaller_rgba(mut image: image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
    for pixel in image.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + MAX_CHANNEL / 2) / MAX_CHANNEL) as u8;
        }
    }
    let mut small = imageops::thumbnail(&image, width, height);
    for pixel in small.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            // A clear pixel (alpha 0) gets color 0.
            *channel = (u32::from(*channel) * MAX_CHANNEL + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |value| value.min(MAX_CHANNEL)) as u8;
        }
    }
    small
}

/// The largest value of an 8-bit color channel.
const MAX_CHANNEL: u32 = 255;

fn frames<'a>(
    decoder: impl AnimationDecoder<'a>,
    limits: &DecodeLimits,
) -> Result<Vec<Frame>, DecodeError> {
    let mut out = Vec::new();
    let mut total_bytes = 0u64;
    for frame in decoder.into_frames() {
        let mut frame = match frame {
            Ok(frame) => frame,
            // A limit stops the whole animation, so it does not show
            // only part of it.
            Err(image::ImageError::Limits(_)) => return Err(DecodeError::AnimationTooLarge),
            // Other errors stop the decode: a decoder can give the same
            // error again on each call, so skipping one can loop for ever
            // (#96 review). The good frames before it still show.
            Err(err) if !out.is_empty() => {
                tracing::debug!("animation stops at a bad frame: {err}");
                break;
            }
            Err(err) => return Err(err.into()),
        };
        if out.len() == limits.max_frames {
            return Err(DecodeError::TooManyFrames(limits.max_frames));
        }
        let buffer = frame.buffer();
        let pixels = u64::from(buffer.width()) * u64::from(buffer.height());
        total_bytes += pixels * BYTES_PER_PIXEL;
        if total_bytes > limits.max_decoded_bytes {
            return Err(DecodeError::AnimationTooLarge);
        }
        if let Some((width, height)) =
            display_size(buffer.width(), buffer.height(), limits.max_display_side)
        {
            frame = smaller_frame(frame, width, height);
        }
        to_bgra(frame.buffer_mut());
        out.push(frame);
    }
    if out.is_empty() {
        return Err(DecodeError::Invalid("no frame could be decoded".into()));
    }
    Ok(out)
}

/// RGBA → BGRA, in place.
fn to_bgra(image: &mut image::RgbaImage) {
    let (pixels, _) = image.as_chunks_mut::<{ BYTES_PER_PIXEL as usize }>();
    for pixel in pixels {
        pixel.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use image::{
        Delay, ImageEncoder as _, RgbaImage,
        codecs::{gif::GifEncoder, png::PngEncoder},
    };

    use super::*;

    fn decode_err(bytes: &[u8], limits: &DecodeLimits) -> DecodeError {
        decode(bytes, limits).err().expect("an error")
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        PngEncoder::new(&mut out)
            .write_image(&image, width, height, image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    }

    fn gif(frames: usize) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut out);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .unwrap();
            for _ in 0..frames {
                let image = RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255]));
                encoder
                    .encode_frame(Frame::from_parts(
                        image,
                        0,
                        0,
                        Delay::from_numer_denom_ms(10, 1),
                    ))
                    .unwrap();
            }
        }
        out
    }

    /// The PNG signature, an IHDR chunk that declares `width` × `height`
    /// and an empty IDAT chunk: a "bomb" header in 45 bytes.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA, no interlace.
        let crc = crc32(&ihdr);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(&ihdr);
        out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IDAT");
        out.extend_from_slice(&crc32(b"IDAT").to_be_bytes());
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn a_png_decodes_to_bgra() {
        let frames = decode(&png(3, 2), &DecodeLimits::default()).unwrap();
        assert_eq!(frames.len(), 1);
        let buffer = frames[0].buffer();
        assert_eq!(buffer.dimensions(), (3, 2));
        assert_eq!(buffer.get_pixel(0, 0).0, [30, 20, 10, 255]);
    }

    #[test]
    fn extra_bytes_after_a_valid_image_do_nothing() {
        let mut bytes = png(2, 2);
        bytes.extend_from_slice(b"\x7fELF payload that is never run");
        assert_eq!(decode(&bytes, &DecodeLimits::default()).unwrap().len(), 1);
    }

    #[test]
    fn a_bomb_header_is_refused_before_the_decode() {
        let bytes = png_header(10_000, 10_001);
        assert_eq!(
            decode_err(&bytes, &DecodeLimits::default()),
            (DecodeError::TooLarge {
                width: 10_000,
                height: 10_001
            })
        );
    }

    #[test]
    fn a_side_over_the_texture_limit_is_refused() {
        let bytes = png_header(MAX_SIDE + 1, 1);
        assert!(matches!(
            decode(&bytes, &DecodeLimits::default()),
            Err(DecodeError::TooLarge { .. })
        ));
    }

    #[test]
    fn the_pixel_limit_applies() {
        let limits = DecodeLimits {
            max_pixels: 5,
            ..DecodeLimits::default()
        };
        assert!(decode(&png(2, 2), &limits).is_ok());
        assert!(matches!(
            decode(&png(3, 2), &limits),
            Err(DecodeError::TooLarge { .. })
        ));
    }

    #[test]
    fn a_large_image_is_made_smaller_with_its_aspect_ratio() {
        let limits = DecodeLimits {
            max_display_side: 10,
            ..DecodeLimits::default()
        };
        let frames = decode(&png(40, 20), &limits).unwrap();
        assert_eq!(frames[0].buffer().dimensions(), (10, 5));
        // The color stays, in BGRA order.
        assert_eq!(frames[0].buffer().get_pixel(3, 3).0, [30, 20, 10, 255]);
        let frames = decode(&png(3, 400), &limits).unwrap();
        assert_eq!(frames[0].buffer().dimensions(), (1, 10));
        // An image that fits keeps its size.
        let frames = decode(&png(10, 7), &limits).unwrap();
        assert_eq!(frames[0].buffer().dimensions(), (10, 7));
    }

    #[test]
    fn clear_pixels_do_not_darken_the_edges() {
        // Left part clear black, right part white: after the downscale,
        // the edge pixels are white with less alpha, not gray. The edge is
        // inside a 5-pixel box of the downscale, so one box mixes both.
        let image = RgbaImage::from_fn(40, 20, |x, _| {
            if x < 22 {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([255, 255, 255, 255])
            }
        });
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(&image, 40, 20, image::ExtendedColorType::Rgba8)
            .unwrap();
        let limits = DecodeLimits {
            max_display_side: 8,
            ..DecodeLimits::default()
        };
        let frames = decode(&bytes, &limits).unwrap();
        let mut partial = 0;
        for pixel in frames[0].buffer().pixels() {
            let [b, g, r, a] = pixel.0;
            if a > 0 {
                assert!(r >= 250 && g >= 250 && b >= 250, "{:?}", pixel.0);
            }
            if a > 0 && a < 255 {
                partial += 1;
            }
        }
        assert!(partial > 0, "the test needs a blended edge");
    }

    #[test]
    fn animation_frames_are_made_smaller_too() {
        let limits = DecodeLimits {
            max_display_side: 1,
            ..DecodeLimits::default()
        };
        let frames = decode(&gif(3), &limits).unwrap();
        assert_eq!(frames.len(), 3);
        for frame in &frames {
            assert_eq!(frame.buffer().dimensions(), (1, 1));
            assert_eq!(frame.delay(), Delay::from_numer_denom_ms(10, 1));
        }
    }

    #[test]
    fn display_sizes() {
        assert_eq!(display_size(4096, 100, 4096), None);
        assert_eq!(display_size(10_315, 7_049, 4096), Some((4096, 2799)));
        assert_eq!(display_size(10_800, 5_400, 4096), Some((4096, 2048)));
        assert_eq!(display_size(16_384, 1, 4096), Some((4096, 1)));
    }

    #[test]
    fn an_animation_keeps_its_frames() {
        assert_eq!(decode(&gif(3), &DecodeLimits::default()).unwrap().len(), 3);
    }

    /// Decode on another thread, and fail if it takes too long: a decode
    /// must always end (#96 review).
    fn decode_in_time(bytes: Vec<u8>) -> Result<usize, DecodeError> {
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            done.send(decode(&bytes, &DecodeLimits::default()).map(|frames| frames.len()))
                .ok();
        });
        result
            .recv_timeout(DECODE_TIME_LIMIT)
            .expect("the decode did not end")
    }

    /// Far more than a decode of a few small frames needs.
    const DECODE_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

    #[test]
    fn a_truncated_animation_ends() {
        let full = gif(3);
        // Cut it at each length: some cuts are in a frame, some between.
        for len in (full.len() / 2)..full.len() {
            let result = decode_in_time(full[..len].to_vec());
            assert!(
                matches!(result, Ok(1..=3) | Err(DecodeError::Invalid(_))),
                "{len}: {result:?}"
            );
        }
    }

    #[test]
    fn too_many_frames_are_refused() {
        let limits = DecodeLimits {
            max_frames: 2,
            ..DecodeLimits::default()
        };
        assert_eq!(
            decode_err(&gif(3), &limits),
            (DecodeError::TooManyFrames(2))
        );
    }

    #[test]
    fn frames_over_the_byte_limit_are_refused() {
        let limits = DecodeLimits {
            // Two 2 × 2 frames: 32 bytes.
            max_decoded_bytes: 31,
            ..DecodeLimits::default()
        };
        assert_eq!(
            decode_err(&gif(2), &limits),
            (DecodeError::AnimationTooLarge)
        );
    }

    #[test]
    fn other_formats_are_refused() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
        let bmp = b"BM\x00\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00";
        for bytes in [&svg[..], &bmp[..], b"", b"<html></html>"] {
            assert_eq!(
                decode_err(bytes, &DecodeLimits::default()),
                (DecodeError::UnsupportedFormat)
            );
        }
    }

    fn bmp(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, image::ImageFormat::Bmp).unwrap();
        out.into_inner()
    }

    #[test]
    fn local_formats_decode_only_for_local_files() {
        let local = DecodeLimits {
            formats: LOCAL_FORMATS,
            ..DecodeLimits::default()
        };
        for format in [
            image::ImageFormat::Bmp,
            image::ImageFormat::Tiff,
            image::ImageFormat::Ico,
        ] {
            let image = RgbaImage::from_pixel(4, 3, Rgba([10, 20, 30, 255]));
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            let bytes = bytes.into_inner();
            let frames = decode(&bytes, &local).unwrap();
            assert_eq!(frames[0].buffer().dimensions(), (4, 3), "{format:?}");
            assert_eq!(
                decode_err(&bytes, &DecodeLimits::default()),
                DecodeError::UnsupportedFormat,
                "{format:?}"
            );
        }
    }

    #[test]
    fn local_formats_have_the_same_limits() {
        let limits = DecodeLimits {
            formats: LOCAL_FORMATS,
            max_pixels: 5,
            ..DecodeLimits::default()
        };
        assert!(matches!(
            decode(&bmp(3, 2), &limits),
            Err(DecodeError::TooLarge { .. })
        ));
    }

    #[test]
    fn broken_data_is_an_error_not_a_panic() {
        let mut bytes = png(4, 4);
        let len = bytes.len();
        bytes.truncate(len / 2);
        assert!(matches!(
            decode(&bytes, &DecodeLimits::default()),
            Err(DecodeError::Invalid(_))
        ));
        let mut jpeg = b"\xff\xd8\xff".to_vec();
        jpeg.extend(std::iter::repeat_n(0xAB, 64));
        assert!(decode(&jpeg, &DecodeLimits::default()).is_err());
    }
}
