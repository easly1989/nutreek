//! R-34 of specs/integrations.md: the sizes of a recipe's photo and of its thumbnail.

/// The long side of the stored photo.
pub const MAX_SIDE: u32 = 1200;
/// The side of the square thumbnail.
pub const THUMB_SIDE: u32 = 160;
/// A larger picture is refused before it is decoded.
const MAX_PIXELS: u64 = 16_000_000;

pub fn is_accepted(width: u32, height: u32) -> bool {
    (1..=MAX_PIXELS).contains(&(u64::from(width) * u64::from(height)))
}

/// Scaled down, never up, so that no side is above `limit`; the ratio is kept.
pub fn fit(width: u32, height: u32, limit: u32) -> (u32, u32) {
    if width <= limit && height <= limit {
        return (width, height);
    }
    let scaled = |side: u32, long: u32| {
        let (side, long) = (u64::from(side), u64::from(long));
        // Not above `limit`, as `side <= long`.
        ((side * u64::from(limit) + long / 2) / long).max(1) as u32
    };
    if width >= height {
        (limit, scaled(height, width))
    } else {
        (scaled(width, height), limit)
    }
}

/// The square in the middle: its left, its top and its side.
pub fn crop(width: u32, height: u32) -> (u32, u32, u32) {
    let side = width.min(height);
    ((width - side) / 2, (height - side) / 2, side)
}

/// The pixels, from the first to before the second, of `source` that pixel `i` of `target` is the
/// average of; at least one.
pub fn span(i: u32, target: u32, source: u32) -> (u32, u32) {
    let edge = |i: u32| (u64::from(i) * u64::from(source) / u64::from(target)) as u32;
    let start = edge(i);
    (start, edge(i + 1).max(start + 1))
}
