//! Image metadata, color and alpha decode (spec 11.3).
//!
//! MVP decoder coverage (WP02): PNG → RGBA-8 (straight, NOT premultiplied).
//! Unknown image formats error as UnsupportedDecoder at dispatch; corrupt
//! bytes as Decode. GPU textures derived later key on content + this config.

use crate::{AssetError, AssetResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// RGBA8, straight alpha (not premultiplied) — render compositor contract.
    pub rgba: Vec<u8>,
    /// True when the source format carries an alpha channel.
    pub has_alpha: bool,
    /// Stable decoder configuration fragment for derived-cache keys.
    pub configuration: &'static str,
}

/// Decode PNG bytes to RGBA-8 + metadata.
pub fn decode_png_rgba8(bytes: &[u8]) -> crate::AssetResult<DecodedImage> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| AssetError::Decode(format!("png: {e}")))?;
    let rgba_img = img.to_rgba8();
    let has_alpha = png_has_alpha(bytes, rgba_img.width(), rgba_img.height())?;

    Ok(DecodedImage {
        width: rgba_img.width(),
        height: rgba_img.height(),
        rgba: rgba_img.into_raw(),
        has_alpha,
        configuration: "png-rgba8-straight",
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PngRgba8Info {
    pub width: u32,
    pub height: u32,
    pub srgb: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlphaStats {
    pub bounds: Option<[u32; 4]>,
    pub nonzero_alpha: u64,
    pub zero_alpha_rgb: u64,
}

pub fn inspect_png_rgba8(bytes: &[u8]) -> AssetResult<PngRgba8Info> {
    let invalid = |message: &str| AssetError::Decode(format!("png: {message}"));
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(invalid("bad PNG signature"));
    }
    if bytes.len() < 33 {
        return Err(invalid("truncated PNG"));
    }
    let ihdr_len =
        u32::from_be_bytes(bytes[8..12].try_into().map_err(|_| invalid("truncated IHDR"))?);
    if ihdr_len != 13 || &bytes[12..16] != b"IHDR" {
        return Err(invalid("missing IHDR"));
    }
    let width = u32::from_be_bytes(
        bytes[16..20].try_into().map_err(|_| invalid("truncated IHDR"))?,
    );
    let height = u32::from_be_bytes(
        bytes[20..24].try_into().map_err(|_| invalid("truncated IHDR"))?,
    );
    let depth = bytes[24];
    let color = bytes[25];
    let compression = bytes[26];
    let filter = bytes[27];
    let interlace = bytes[28];
    if width == 0 || height == 0 {
        return Err(invalid("zero-sized PNG"));
    }
    if depth != 8 || color != 6 {
        return Err(invalid("expected 8-bit RGBA"));
    }
    if compression != 0 || filter != 0 || interlace != 0 {
        return Err(invalid("unsupported PNG encoding"));
    }
    let mut position = 33usize;
    let mut srgb = false;
    let mut saw_iend = false;
    while position + 12 <= bytes.len() {
        let length = u32::from_be_bytes(
            bytes[position..position + 4]
                .try_into()
                .map_err(|_| invalid("truncated chunk"))?,
        ) as usize;
        let kind = &bytes[position + 4..position + 8];
        let end = position
            .checked_add(12)
            .and_then(|value| value.checked_add(length))
            .ok_or_else(|| invalid("PNG chunk overflow"))?;
        if end > bytes.len() {
            return Err(invalid("truncated PNG chunk"));
        }
        if kind == b"sRGB" {
            if srgb {
                return Err(invalid("duplicate sRGB chunk"));
            }
            if length != 1 {
                return Err(invalid("invalid sRGB chunk"));
            }
            if bytes[position + 8] > 3 {
                return Err(invalid("invalid sRGB rendering intent"));
            }
            srgb = true;
        }
        position = end;
        if kind == b"IEND" {
            if length != 0 {
                return Err(invalid("IEND must be empty"));
            }
            if end != bytes.len() {
                return Err(invalid("trailing data after IEND"));
            }
            saw_iend = true;
            break;
        }
    }
    if !saw_iend {
        return Err(invalid("missing IEND"));
    }
    Ok(PngRgba8Info { width, height, srgb })
}

pub fn alpha_stats(image: &DecodedImage) -> AlphaStats {
    let (pixels, remainder) = image.rgba.as_chunks::<4>();
    debug_assert!(remainder.is_empty(), "DecodedImage RGBA buffer is truncated");
    let mut min_x = image.width;
    let mut min_y = image.height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut nonzero_alpha = 0u64;
    let mut zero_alpha_rgb = 0u64;
    for (index, pixel) in pixels.iter().enumerate() {
        if pixel[3] == 0 {
            if pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 0 {
                zero_alpha_rgb += 1;
            }
            continue;
        }
        nonzero_alpha += 1;
        let x = (index % image.width as usize) as u32;
        let y = (index / image.width as usize) as u32;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let bounds = if nonzero_alpha == 0 {
        None
    } else {
        Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
    };
    AlphaStats { bounds, nonzero_alpha, zero_alpha_rgb }
}

/// PNG alpha detection by parsing the IHDR color-type byte directly
/// (7 = palette, 3 = RGB, 0 = gray → no alpha; 6 = RGBA, 4 = gray+alpha →
/// alpha). Structure: 8-byte signature, 4-byte length, "IHDR", then the
/// 13-byte IHDR payload starts at offset 16; color type = byte at offset 25.
/// A palette indexed image can still carry a tRNS chunk, but that is an
/// informational alpha — not counted here (documented decoder limitation).
fn png_has_alpha(bytes: &[u8], w: u32, h: u32) -> crate::AssetResult<bool> {
    if bytes.len() < 26 {
        return Err(AssetError::Decode(format!("png too small for IHDR ({w}x{h})")));
    }
    if bytes[12..16] != *b"IHDR" {
        return Err(AssetError::Decode("png missing IHDR".into()));
    }
    Ok(matches!(bytes[25], 4 | 6))
}
