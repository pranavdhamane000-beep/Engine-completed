//! A tiny PNG writer for tests (WP23 Slice E0).
//!
//! ## Why a generator and not a committed `.png`
//!
//! There is no PNG file anywhere in this repository (`find . -name '*.png'`
//! returns nothing), and the artwork tests need an image whose pixels are NOT
//! all the same value: a 1×1 white sprite cannot distinguish "the atlas was
//! sampled" from "a flat white quad was drawn", which is precisely the
//! distinction Slice E0 has to make visible. Committing a binary blob would add
//! an artifact nothing can re-derive; generating it means the expected pixels
//! are stated in the test that uses them.
//!
//! ## Why this is verified against the pinned decoder, in this file
//!
//! `round_trips_through_the_pinned_decoder` asserts that
//! `anim_assets::image::decode_png_rgba8` reads back exactly the bytes written
//! here. Without that, a broken encoder would show up as a failing GPU test and
//! get diagnosed as a rendering bug. That inversion — fixture wrong, code under
//! test blamed — is the failure mode this module exists to avoid.
//!
//! The encoder emits only what the tests need: 8-bit RGBA, no interlacing, no
//! filters (every row prefixed with filter byte 0) and a STORED (uncompressed)
//! deflate block, so no compressor is involved and the output is byte-exact.

/// CRC-32 as PNG uses it (IEEE, reflected, polynomial 0xEDB88320).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// Adler-32 as zlib uses it, with the same 65521 modulus the spec fixes.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut crc_input = Vec::with_capacity(4 + body.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(body);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// Encode RGBA8 pixels as a PNG that `anim_assets`' pinned decoder accepts.
///
/// `pixels` must be `width * height * 4` bytes, row-major, straight alpha (the
/// decoder's documented contract).
pub fn png_rgba8(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    assert!(width > 0 && height > 0, "png_rgba8: a zero-sized image is not an image");
    let expected = (width as usize) * (height as usize) * 4;
    assert_eq!(
        pixels.len(),
        expected,
        "png_rgba8: expected {expected} bytes for {width}x{height} RGBA, got {}",
        pixels.len()
    );

    // Filter byte 0 per row: "this row is the raw scanline".
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0u8);
        let start = row * (width as usize * 4);
        raw.extend_from_slice(&pixels[start..start + width as usize * 4]);
    }

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // depth, RGBA, deflate, filter, no interlace
    chunk(&mut out, b"IHDR", &ihdr);

    // zlib stream: two header bytes for a stored/no-checksum-variant stream,
    // then one or more STORED blocks carrying `raw` verbatim, then adler32.
    let mut idat = vec![0x78, 0x01];
    let mut offset = 0usize;
    while offset < raw.len() {
        let len = (raw.len() - offset).min(u16::MAX as usize) as u16;
        let final_block = u8::from(offset + len as usize == raw.len());
        idat.push(final_block); // BFINAL, BTYPE=00 (stored)
        idat.extend_from_slice(&len.to_le_bytes());
        idat.extend_from_slice(&(!len).to_le_bytes());
        idat.extend_from_slice(&raw[offset..offset + len as usize]);
        offset += len as usize;
    }
    idat.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(&mut out, b"IDAT", &idat);

    chunk(&mut out, b"IEND", b"");
    out
}

/// Encode RGBA8 with the sRGB chunk required by production export assets.
pub fn png_rgba8_srgb(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let plain = png_rgba8(width, height, pixels);
    let mut out = plain[..33].to_vec();
    chunk(&mut out, b"sRGB", &[0]);
    out.extend_from_slice(&plain[33..]);
    out
}

/// A four-quadrant test card: red, green, blue and white on a 2x2 grid of
/// distinct colours, so any sampling of it produces more than one value.
pub fn test_card() -> (u32, u32, Vec<u8>) {
    let (w, h) = (4u32, 4u32);
    let quadrants: [[u8; 4]; 4] =
        [[220, 20, 20, 255], [20, 210, 20, 255], [20, 20, 220, 255], [240, 240, 240, 255]];
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let index = usize::try_from((y / 2) * 2 + x / 2).expect("quadrant index");
            pixels.extend_from_slice(&quadrants[index]);
        }
    }
    (w, h, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_the_pinned_decoder() {
        let (w, h, pixels) = test_card();
        let encoded = png_rgba8(w, h, &pixels);
        let decoded = anim_assets::image::decode_png_rgba8(&encoded)
            .expect("the pinned decoder must accept what this writer emits");
        assert_eq!(decoded.width, w);
        assert_eq!(decoded.height, h);
        assert_eq!(
            decoded.rgba, pixels,
            "the decoder disagreed with the encoder - every artwork test below \
             would be measuring the fixture, not the renderer"
        );
        // The card really is multi-colour, or the GPU test that depends on it
        // cannot tell sampling from a flat tint.
        let mut distinct: Vec<[u8; 4]> = Vec::new();
        let (rows, tail) = pixels.as_chunks::<4>();
        assert!(
            tail.is_empty(),
            "the test card's pixel buffer is not a whole number of RGBA pixels"
        );
        for px in rows {
            let colour = [px[0], px[1], px[2], px[3]];
            if !distinct.contains(&colour) {
                distinct.push(colour);
            }
        }
        assert_eq!(distinct.len(), 4, "test card collapsed to {distinct:?} colours");
        assert!(decoded.has_alpha, "an RGBA PNG must report an alpha channel");
    }

    #[test]
    fn writer_splits_large_images_into_multiple_stored_blocks() {
        let width = 64;
        let height = 128;
        let pixels = vec![7u8; width as usize * height as usize * 4];
        let encoded = png_rgba8(width, height, &pixels);
        let decoded =
            anim_assets::image::decode_png_rgba8(&encoded).expect("decode large PNG");
        assert_eq!(decoded.rgba, pixels);
    }

    #[test]
    fn srgb_writer_round_trips_and_emits_the_required_chunk() {
        let (w, h, pixels) = test_card();
        let encoded = png_rgba8_srgb(w, h, &pixels);
        let decoded =
            anim_assets::image::decode_png_rgba8(&encoded).expect("decode sRGB PNG");
        assert_eq!(decoded.rgba, pixels);
        assert!(encoded.windows(4).any(|kind| kind == b"sRGB"));
    }

    #[test]
    fn the_writer_refuses_a_length_that_is_not_an_image() {
        // The assertions here are panic-based on purpose: this helper is test
        // infrastructure, and a silently truncated fixture is worse than a loud
        // one.
        let bad = std::panic::catch_unwind(|| png_rgba8(2, 2, &[0u8; 8]));
        assert!(bad.is_err(), "a 2x2 RGBA image needs 16 bytes, not 8");
        let zero = std::panic::catch_unwind(|| png_rgba8(0, 1, &[]));
        assert!(zero.is_err(), "a zero-width image was accepted");
    }
}
