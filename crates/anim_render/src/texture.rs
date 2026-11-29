//! Atlas-backed artwork sampling (WP23 Slice E0).
//!
//! ## Why this module exists
//!
//! Measured on 2026-11-19, before this file existed: the renderer never sampled
//! artwork. The only `texture_2d` in the entire WGSL set were `post.wgsl` and
//! `output.wgsl` reading *render targets*; `scene.wgsl`, `ordered_2d.wgsl` and
//! `transparent.wgsl` had no sampler, `InstanceData` had no texture field, and
//! `anim_assets::image::decode_png_rgba8` had **zero callers outside
//! `anim_assets`**. `node.asset` was used as a visibility filter and nothing else
//! — every exported pixel was a flat tint, which is why the export fixture's 1×1
//! PNG proved nothing about artwork and why `asset-bearing` in the golden
//! comments meant "drawn", not "textured".
//!
//! One atlas, one binding, one sampler: artwork becomes pixels without giving the
//! storage array a per-instance texture pointer that WebGPU's downlevel limits
//! cannot express. Cells are padded and UVs inset by half a texel, so linear
//! filtering at a sprite's edge cannot pull colour from its neighbour — that is
//! the failure mode a naive atlas has, and `neighbour_padding_survives_a_half_texel_
//! inset` is the test for it.
//!
//! ## Layering
//!
//! `anim_render` deliberately does not know about assets, decoders or
//! `anim_assets`. The caller hands in `(AssetId, RgbaImage)` — a byte buffer and
//! dimensions — and gets back an [`Atlas`] whose rectangles it can bind into
//! `InstanceData::uv_rect`. Decoding stays where it belongs (WP02).

use anim_core::id::AssetId;
use std::collections::BTreeMap;

/// Longest edge the packer will produce. Chosen from the WP00 probe's limits for
/// this adapter class rather than invented; `anim_render::memory` accounts for
/// the allocation with the same number, so an oversized project is refused with a
/// named error instead of stalling the device.
pub const ATLAS_MAX_WIDTH: u32 = 4096;
/// See [`ATLAS_MAX_WIDTH`].
pub const ATLAS_MAX_HEIGHT: u32 = 4096;

/// Empty space kept between cells and at the atlas border, in texels. A linear
/// sample at a sprite edge reads up to half a texel outside the requested
/// coordinate; this much padding means it reads this sprite's own border, not the
/// neighbour's.
pub const ATLAS_PADDING_TEXELS: u32 = 1;

/// One decoded RGBA8 image, as raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// Row-major, 4 bytes per pixel, length exactly `width * height * 4`.
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// Construct with the length invariant checked at the boundary, because a
    /// short pixel buffer otherwise becomes garbage texels rather than an error.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, AtlasError> {
        let name = String::new();
        if width == 0 || height == 0 {
            return Err(AtlasError::ZeroSized { asset: name });
        }
        let expected = (width as usize) * (height as usize) * 4;
        if pixels.len() != expected {
            return Err(AtlasError::PixelLengthMismatch {
                asset: name,
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self { width, height, pixels })
    }
}

/// Where one image sits in the atlas, in texels and in normalized coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasEntry {
    pub asset: AssetId,
    /// Destination rectangle INCLUDING the padding ring's inner edge.
    pub rect: AtlasRect,
    /// `[u0, v0, u1, v1]`, already inset by half a texel for linear filtering.
    pub uv: [f32; 4],
}

/// A cell's rectangle in atlas texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A packed atlas: the bytes to upload and the rectangles to bind.
#[derive(Debug, Clone, PartialEq)]
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8, length exactly `width * height * 4`, transparent (0)
    /// wherever no sprite was written.
    pub pixels: Vec<u8>,
    pub entries: Vec<AtlasEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasLocation {
    pub page: usize,
    pub uv: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct AtlasSet {
    pub pages: Vec<Atlas>,
    pub locations: BTreeMap<AssetId, AtlasLocation>,
}

impl AtlasSet {
    #[must_use]
    pub fn resolve(&self, asset: AssetId) -> Option<AtlasLocation> {
        self.locations.get(&asset).copied()
    }

    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.pages.iter().map(Atlas::byte_size).sum()
    }
}

impl Atlas {
    /// The UV rectangle for one asset, or `None` when it is not in this atlas.
    /// A miss is not an error at the call site: the item simply keeps the
    /// flat-quad path, which is what every pre-E0 golden exercises.
    #[must_use]
    pub fn uv_for(&self, asset: AssetId) -> Option<[f32; 4]> {
        self.entries.iter().find(|entry| entry.asset == asset).map(|entry| entry.uv)
    }

    /// Bytes the upload occupies, for §16 memory accounting.
    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.pixels.len()
    }
}

/// Why a set of images could not be packed. Every variant names the asset or the
/// bound it hit, because "atlas failed" tells a user nothing about which artwork
/// to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtlasError {
    /// Nothing to pack. Refused rather than answered with a 0×0 texture, which
    /// would fail at upload time with a less informative message.
    Empty,
    /// A zero-width or zero-height image.
    ZeroSized { asset: String },
    /// Pixel length did not match `width * height * 4`.
    PixelLengthMismatch { asset: String, expected: usize, actual: usize },
    /// The same asset twice, which would give two rectangles for one drawing.
    DuplicateAsset { asset: String },
    /// One image larger than the atlas bounds.
    ExceedsCellLimit { asset: String, width: u32, height: u32 },
    /// The set needs more than [`ATLAS_MAX_WIDTH`]/[`ATLAS_MAX_HEIGHT`].
    ExceedsAtlasCapacity { needed_width: u32, needed_height: u32 },
}

impl std::fmt::Display for AtlasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Written by hand rather than derived, because the sentence is the
        // product: a caller that only has `format!("{e}")` still has to learn
        // which asset to fix and which bound it hit.
        match self {
            AtlasError::Empty => write!(f, "no images were given to pack"),
            AtlasError::ZeroSized { asset } => {
                write!(f, "asset {asset} has a zero width or height")
            }
            AtlasError::PixelLengthMismatch { asset, expected, actual } => write!(
                f,
                "asset {asset} carries {actual} pixel bytes where {expected} were required"
            ),
            AtlasError::DuplicateAsset { asset } => {
                write!(f, "asset {asset} was given to the packer twice")
            }
            AtlasError::ExceedsCellLimit { asset, width, height } => write!(
                f,
                "asset {asset} is {width}x{height}, larger than the atlas limit                  {ATLAS_MAX_WIDTH}x{ATLAS_MAX_HEIGHT}"
            ),
            AtlasError::ExceedsAtlasCapacity { needed_width, needed_height } => write!(
                f,
                "the packed atlas would need {needed_width}x{needed_height}, larger than                  the limit {ATLAS_MAX_WIDTH}x{ATLAS_MAX_HEIGHT}"
            ),
        }
    }
}

impl std::error::Error for AtlasError {}

/// Load the project's verified image assets through the same pinned decoders
/// for offline export and desktop preview.
pub fn load_project_atlas(
    store: &anim_assets::AssetStore,
    manifest: &anim_assets::AssetManifest,
) -> Result<Option<Atlas>, ProjectAtlasError> {
    let images = load_project_images(store, manifest)?;
    if images.is_empty() {
        Ok(None)
    } else {
        pack_atlas(&images).map(Some).map_err(ProjectAtlasError::Pack)
    }
}

pub fn load_project_atlas_set(
    store: &anim_assets::AssetStore,
    manifest: &anim_assets::AssetManifest,
) -> Result<Option<AtlasSet>, ProjectAtlasError> {
    let images = load_project_images(store, manifest)?;
    if images.is_empty() {
        Ok(None)
    } else {
        pack_atlas_pages(&images).map(Some).map_err(ProjectAtlasError::Pack)
    }
}

fn load_project_images(
    store: &anim_assets::AssetStore,
    manifest: &anim_assets::AssetManifest,
) -> Result<Vec<(AssetId, RgbaImage)>, ProjectAtlasError> {
    let resolver = anim_assets::AssetResolver::new(store, manifest);
    let mut images = Vec::new();
    for (&id, entry) in &manifest.records {
        if entry.kind != anim_assets::AssetKind::Image {
            continue;
        }
        let path = resolver
            .resolve_verified(id)
            .map_err(|error| ProjectAtlasError::Asset(error.to_string()))?
            .canonical_path;
        let bytes = std::fs::read(&path).map_err(|error| {
            ProjectAtlasError::Asset(format!("{}: {error}", path.display()))
        })?;
        match anim_assets::decode::dispatch(entry.kind, entry.importer_version, &bytes)
            .map_err(|error| ProjectAtlasError::Asset(format!("decode {id}: {error}")))?
        {
            anim_assets::decode::DecodedAsset::Image(image) => images.push((
                id,
                RgbaImage { width: image.width, height: image.height, pixels: image.rgba },
            )),
            anim_assets::decode::DecodedAsset::Audio(_) => {
                return Err(ProjectAtlasError::Asset(format!(
                    "asset {id} is declared Image but decoded as audio"
                )));
            }
        }
    }
    Ok(images)
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectAtlasError {
    #[error("{0}")]
    Asset(String),
    #[error("atlas: {0}")]
    Pack(AtlasError),
}

/// Pack images into a shelf (row) atlas.
///
/// **The layout is a function of the asset identities, not of the argument
/// order.** Inputs are sorted by `AssetId` first, exactly as `gpu_arena::
/// pack_packets` sorts by `(bucket, sort_key)`: two runs over the same project
/// must upload the same bytes to the same texels, or `pcm_hash`-style output
/// determinism cannot hold for pixels and every golden becomes order-dependent.
/// The shelf rule itself is deterministic given that order: fill a row left to
/// right, start a new row when the next cell would exceed [`ATLAS_MAX_WIDTH`].
pub fn pack_atlas(images: &[(AssetId, RgbaImage)]) -> Result<Atlas, AtlasError> {
    if images.is_empty() {
        return Err(AtlasError::Empty);
    }
    let ordered = validated_order(images)?;

    let pad = ATLAS_PADDING_TEXELS;
    // Each cell occupies its image plus a padding ring on the left and top; the
    // ring on the right and bottom is the next cell's left/top, and the atlas
    // border gets its own closing ring at the end.
    let cell_w = |image: &RgbaImage| image.width + pad;
    let cell_h = |image: &RgbaImage| image.height + pad;

    let mut cursor_x = pad;
    let mut cursor_y = pad;
    let mut row_height = 0u32;
    let mut widest = 0u32;
    let mut rects: Vec<AtlasRect> = Vec::with_capacity(ordered.len());
    for (id, image) in &ordered {
        let w = cell_w(image);
        let h = cell_h(image);
        if cursor_x + w > ATLAS_MAX_WIDTH {
            cursor_x = pad;
            cursor_y += row_height + pad;
            row_height = 0;
        }
        rects.push(AtlasRect {
            x: cursor_x,
            y: cursor_y,
            width: image.width,
            height: image.height,
        });
        cursor_x += w;
        row_height = row_height.max(h);
        widest = widest.max(cursor_x);
        let _ = id;
    }
    let need_w = widest + pad;
    let need_h = cursor_y + row_height + pad;
    if need_w > ATLAS_MAX_WIDTH || need_h > ATLAS_MAX_HEIGHT {
        return Err(AtlasError::ExceedsAtlasCapacity {
            needed_width: need_w,
            needed_height: need_h,
        });
    }

    Ok(build_atlas(&ordered, rects, need_w, need_h))
}

fn validated_order(
    images: &[(AssetId, RgbaImage)],
) -> Result<Vec<(AssetId, &RgbaImage)>, AtlasError> {
    let mut ordered: Vec<(AssetId, &RgbaImage)> =
        images.iter().map(|(id, img)| (*id, img)).collect();
    ordered.sort_by_key(|(id, _)| *id);

    let mut seen: Vec<AssetId> = Vec::with_capacity(ordered.len());
    for (id, image) in &ordered {
        if seen.contains(id) {
            return Err(AtlasError::DuplicateAsset { asset: id.to_string() });
        }
        seen.push(*id);
        if image.width == 0 || image.height == 0 {
            return Err(AtlasError::ZeroSized { asset: id.to_string() });
        }
        if image.width > ATLAS_MAX_WIDTH || image.height > ATLAS_MAX_HEIGHT {
            return Err(AtlasError::ExceedsCellLimit {
                asset: id.to_string(),
                width: image.width,
                height: image.height,
            });
        }
        let expected = (image.width as usize) * (image.height as usize) * 4;
        if image.pixels.len() != expected {
            return Err(AtlasError::PixelLengthMismatch {
                asset: id.to_string(),
                expected,
                actual: image.pixels.len(),
            });
        }
    }
    Ok(ordered)
}

fn build_atlas(
    ordered: &[(AssetId, &RgbaImage)],
    rects: Vec<AtlasRect>,
    width: u32,
    height: u32,
) -> Atlas {
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    for (rect, (_, image)) in rects.iter().zip(ordered.iter()) {
        for row in 0..image.height {
            let src = (row as usize) * (image.width as usize) * 4;
            let dst =
                ((rect.y + row) as usize) * (width as usize) * 4 + (rect.x as usize) * 4;
            pixels[dst..dst + (image.width as usize) * 4]
                .copy_from_slice(&image.pixels[src..src + (image.width as usize) * 4]);
        }
    }

    // UVs are inset by half a texel INSIDE the sprite rectangle, so a linear
    // sample at u0 cannot read the padding ring's own neighbour: the ring exists
    // to be read into, and the inset is what makes it read this sprite's edge.
    let entries: Vec<AtlasEntry> = rects
        .iter()
        .zip(ordered.iter())
        .map(|(rect, (id, image))| {
            let inset = 0.5f32 / width as f32;
            let inset_v = 0.5f32 / height as f32;
            let u0 = rect.x as f32 / width as f32 + inset;
            let v0 = rect.y as f32 / height as f32 + inset_v;
            let u1 = (rect.x + image.width) as f32 / width as f32 - inset;
            let v1 = (rect.y + image.height) as f32 / height as f32 - inset_v;
            AtlasEntry { asset: *id, rect: *rect, uv: [u0, v0, u1, v1] }
        })
        .collect();

    Atlas { width, height, pixels, entries }
}

/// Pack images into deterministic pages without changing the legacy one-atlas
/// result. A set that already fits keeps the exact [`pack_atlas`] layout; only an
/// aggregate capacity refusal starts another page.
pub fn pack_atlas_pages(images: &[(AssetId, RgbaImage)]) -> Result<AtlasSet, AtlasError> {
    match pack_atlas(images) {
        Ok(atlas) => {
            let locations = atlas
                .entries
                .iter()
                .map(|entry| (entry.asset, AtlasLocation { page: 0, uv: entry.uv }))
                .collect();
            return Ok(AtlasSet { pages: vec![atlas], locations });
        }
        Err(AtlasError::ExceedsAtlasCapacity { .. }) => {}
        Err(error) => return Err(error),
    }

    let ordered = validated_order(images)?;
    let pad = ATLAS_PADDING_TEXELS;
    let mut pages = Vec::new();
    let mut locations = BTreeMap::new();
    let mut page_order: Vec<(AssetId, &RgbaImage)> = Vec::new();
    let mut rects: Vec<AtlasRect> = Vec::new();
    let mut cursor_x = pad;
    let mut cursor_y = pad;
    let mut row_height = 0u32;

    for (id, image) in ordered {
        let w = image.width + pad;
        let h = image.height + pad;
        if image.width + 2 * pad > ATLAS_MAX_WIDTH
            || image.height + 2 * pad > ATLAS_MAX_HEIGHT
        {
            return Err(AtlasError::ExceedsAtlasCapacity {
                needed_width: image.width + 2 * pad,
                needed_height: image.height + 2 * pad,
            });
        }
        if cursor_x + w > ATLAS_MAX_WIDTH {
            cursor_x = pad;
            cursor_y += row_height + pad;
            row_height = 0;
        }
        if cursor_y + row_height.max(h) + pad > ATLAS_MAX_HEIGHT {
            push_atlas_page(
                &mut pages,
                &mut locations,
                std::mem::take(&mut page_order),
                std::mem::take(&mut rects),
            );
            cursor_x = pad;
            cursor_y = pad;
            row_height = 0;
        }
        rects.push(AtlasRect {
            x: cursor_x,
            y: cursor_y,
            width: image.width,
            height: image.height,
        });
        page_order.push((id, image));
        cursor_x += w;
        row_height = row_height.max(h);
    }
    push_atlas_page(&mut pages, &mut locations, page_order, rects);
    Ok(AtlasSet { pages, locations })
}

fn push_atlas_page(
    pages: &mut Vec<Atlas>,
    locations: &mut BTreeMap<AssetId, AtlasLocation>,
    ordered: Vec<(AssetId, &RgbaImage)>,
    rects: Vec<AtlasRect>,
) {
    let width = rects.iter().map(|rect| rect.x + rect.width).max().unwrap_or(0)
        + ATLAS_PADDING_TEXELS;
    let height = rects.iter().map(|rect| rect.y + rect.height).max().unwrap_or(0)
        + ATLAS_PADDING_TEXELS;
    let page = pages.len();
    let atlas = build_atlas(&ordered, rects, width, height);
    for entry in &atlas.entries {
        locations.insert(entry.asset, AtlasLocation { page, uv: entry.uv });
    }
    pages.push(atlas);
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::id::AssetId;

    fn asset(n: u128) -> AssetId {
        AssetId::from_u128(n)
    }

    /// A solid image, so cell contents are identifiable by colour alone.
    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage { width, height, pixels: rgba.to_vec().repeat((width * height) as usize) }
    }

    fn pixel(atlas: &Atlas, x: u32, y: u32) -> [u8; 4] {
        let i = ((y as usize) * (atlas.width as usize) + (x as usize)) * 4;
        [atlas.pixels[i], atlas.pixels[i + 1], atlas.pixels[i + 2], atlas.pixels[i + 3]]
    }

    #[test]
    fn layout_is_a_function_of_asset_ids_not_argument_order() {
        let a = (asset(1), solid(4, 4, [255, 0, 0, 255]));
        let b = (asset(2), solid(2, 6, [0, 255, 0, 255]));
        let c = (asset(3), solid(8, 2, [0, 0, 255, 255]));
        let forward = pack_atlas(&[a.clone(), b.clone(), c.clone()]).expect("pack");
        let backward = pack_atlas(&[c.clone(), a.clone(), b.clone()]).expect("pack");
        // The claim is the strong one: not "same size" but "same bytes and the
        // same rectangle for the same asset".
        assert_eq!(forward, backward, "atlas depended on caller order");
        for entry in &forward.entries {
            let expected = if entry.asset == asset(1) {
                [255u8, 0, 0, 255]
            } else if entry.asset == asset(2) {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(
                pixel(&forward, entry.rect.x, entry.rect.y),
                expected,
                "asset {} landed in the wrong cell",
                entry.asset
            );
        }
    }

    #[test]
    fn padding_and_inset_keep_a_neighbour_out_of_a_sprite_edge() {
        // Two sprites side by side, one pure red and one pure blue. The padding
        // ring between them must be transparent, and each sprite's last texel
        // must still be its own colour.
        let atlas = pack_atlas(&[
            (asset(1), solid(4, 4, [255, 0, 0, 255])),
            (asset(2), solid(4, 4, [0, 0, 255, 255])),
        ])
        .expect("pack");
        let first = &atlas.entries[0];
        let second = &atlas.entries[1];
        assert!(
            second.rect.x > first.rect.x + first.rect.width,
            "no padding ring between cells: {:?} {:?}",
            first.rect,
            second.rect
        );
        let gap_x = first.rect.x + first.rect.width;
        assert_eq!(
            pixel(&atlas, gap_x, first.rect.y),
            [0, 0, 0, 0],
            "padding ring not transparent"
        );
        assert_eq!(
            pixel(&atlas, first.rect.x + 3, first.rect.y + 3),
            [255, 0, 0, 255],
            "sprite's own far edge was overwritten"
        );
        assert_eq!(
            pixel(&atlas, second.rect.x + 3, second.rect.y + 3),
            [0, 0, 255, 255],
            "second sprite lost its far edge"
        );
        // And the inset must stay inside its own cell at both ends.
        for entry in &atlas.entries {
            let (u0, v0, u1, v1) = (entry.uv[0], entry.uv[1], entry.uv[2], entry.uv[3]);
            let cell_u0 = entry.rect.x as f32 / atlas.width as f32;
            let cell_v0 = entry.rect.y as f32 / atlas.height as f32;
            let cell_u1 = (entry.rect.x + entry.rect.width) as f32 / atlas.width as f32;
            let cell_v1 = (entry.rect.y + entry.rect.height) as f32 / atlas.height as f32;
            assert!(
                u0 > cell_u0 && v0 > cell_v0,
                "inset reached into the padding: {:?}",
                entry.uv
            );
            assert!(
                u1 < cell_u1 && v1 < cell_v1,
                "inset reached into the padding: {:?}",
                entry.uv
            );
        }
    }

    #[test]
    fn every_rejection_names_what_it_rejected() {
        let good = solid(2, 2, [1, 2, 3, 4]);
        assert_eq!(pack_atlas(&[]), Err(AtlasError::Empty));
        assert!(matches!(
            pack_atlas(&[(asset(1), RgbaImage { width: 0, height: 2, pixels: vec![] })]),
            Err(AtlasError::ZeroSized { .. })
        ));
        assert!(matches!(
            pack_atlas(&[(asset(1), RgbaImage { width: 2, height: 2, pixels: vec![0; 7] })]),
            Err(AtlasError::PixelLengthMismatch { asset, expected: 16, actual: 7 }) if asset == "00000000-0000-0000-0000-000000000001"
        ));
        assert!(matches!(
            pack_atlas(&[(asset(1), good.clone()), (asset(1), good.clone())]),
            Err(AtlasError::DuplicateAsset { .. })
        ));
        assert!(matches!(
            pack_atlas(&[(asset(1), solid(ATLAS_MAX_WIDTH + 1, 1, [0, 0, 0, 0]))]),
            Err(AtlasError::ExceedsCellLimit { .. })
        ));
        // Enough full-width sprites to overflow the height: the packer must say
        // so instead of returning an atlas whose pixels were never written.
        let many: Vec<(AssetId, RgbaImage)> = (1..=8u128)
            .map(|i| (asset(i), solid(ATLAS_MAX_WIDTH, 700, [0, 0, 0, 0])))
            .collect();
        assert!(matches!(pack_atlas(&many), Err(AtlasError::ExceedsAtlasCapacity { .. })));
    }

    #[test]
    fn paged_atlas_preserves_the_legacy_single_page_exactly() {
        let images = [
            (asset(1), solid(4, 4, [255, 0, 0, 255])),
            (asset(2), solid(2, 6, [0, 255, 0, 255])),
            (asset(3), solid(8, 2, [0, 0, 255, 255])),
        ];
        let legacy = pack_atlas(&images).unwrap();
        let paged = pack_atlas_pages(&images).unwrap();
        assert_eq!(paged.pages, vec![legacy.clone()]);
        assert_eq!(paged.locations.len(), images.len());
        for entry in legacy.entries {
            assert_eq!(
                paged.resolve(entry.asset),
                Some(AtlasLocation { page: 0, uv: entry.uv })
            );
        }
    }

    #[test]
    fn paged_atlas_is_deterministic_and_covers_every_asset() {
        let images: Vec<_> = (1..=5u128)
            .map(|id| (asset(id), solid(1024, 3000, [id as u8, 40, 80, 255])))
            .collect();
        let forward = pack_atlas_pages(&images).unwrap();
        let mut shuffled = images.clone();
        shuffled.reverse();
        let backward = pack_atlas_pages(&shuffled).unwrap();
        assert_eq!(forward, backward);
        assert_eq!(forward.pages.len(), 2);
        assert_eq!(forward.locations.len(), images.len());
        assert_eq!(
            forward.byte_size(),
            forward.pages.iter().map(Atlas::byte_size).sum::<usize>()
        );
        for (id, _) in images {
            let location = forward.resolve(id).unwrap();
            let page = &forward.pages[location.page];
            let entry = page.entries.iter().find(|entry| entry.asset == id).unwrap();
            assert_eq!(location.uv, entry.uv);
            assert!(entry.rect.x + entry.rect.width <= page.width);
            assert!(entry.rect.y + entry.rect.height <= page.height);
        }
    }

    #[test]
    fn paged_atlas_still_refuses_a_cell_that_cannot_fit_with_padding() {
        let image = (asset(1), solid(ATLAS_MAX_WIDTH, 1, [0, 0, 0, 0]));
        assert!(matches!(
            pack_atlas_pages(&[image]),
            Err(AtlasError::ExceedsAtlasCapacity { .. })
        ));
    }

    #[test]
    fn new_checks_the_length_invariant_instead_of_trusting_the_caller() {
        // Each refusal names its payload: `PixelLengthMismatch { expected, actual }`
        // is the only thing a caller can act on, and a bare `is_err()` would still
        // pass if the constructor started rejecting for the wrong reason.
        assert!(matches!(
            RgbaImage::new(2, 2, vec![0u8; 15]),
            Err(AtlasError::PixelLengthMismatch { expected: 16, actual: 15, .. })
        ));
        assert!(matches!(RgbaImage::new(0, 1, vec![]), Err(AtlasError::ZeroSized { .. })));
        // And the accepted side is checked for its VALUE, not its variant: a
        // constructor that padded, truncated or dropped `pixels` on the way in
        // would still be `Ok`.
        let image = RgbaImage::new(1, 1, vec![7u8; 4])
            .expect("1x1 with exactly 4 bytes holds the invariant");
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(
            image.pixels.as_slice(),
            &[7u8; 4],
            "the accepted image does not carry the caller's bytes through"
        );
    }
}
