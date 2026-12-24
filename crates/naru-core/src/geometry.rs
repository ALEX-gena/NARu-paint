use std::num::NonZeroU16;

use glam::IVec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

impl TileCoord {
    pub fn containing(pixel: IVec2, tile_size: NonZeroU16) -> Self {
        let size = i32::from(tile_size.get());
        Self {
            x: pixel.x.div_euclid(size),
            y: pixel.y.div_euclid(size),
        }
    }
}

/// Pixel rectangle; `max` is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IRect {
    pub min: IVec2,
    pub max: IVec2,
}

impl IRect {
    pub fn is_empty(self) -> bool {
        self.min.x >= self.max.x || self.min.y >= self.max.y
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let rect = Self {
            min: self.min.max(other.min),
            max: self.max.min(other.max),
        };
        (!rect.is_empty()).then_some(rect)
    }

    /// Tiles touched by the rectangle, row by row.
    pub fn tiles(self, tile_size: NonZeroU16) -> impl Iterator<Item = TileCoord> {
        let range = (!self.is_empty()).then(|| {
            let first = TileCoord::containing(self.min, tile_size);
            let last = TileCoord::containing(self.max - IVec2::ONE, tile_size);
            (first, last)
        });
        range.into_iter().flat_map(|(first, last)| {
            (first.y..=last.y)
                .flat_map(move |y| (first.x..=last.x).map(move |x| TileCoord { x, y }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: NonZeroU16 = NonZeroU16::new(256).unwrap();

    fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> IRect {
        IRect {
            min: IVec2::new(x0, y0),
            max: IVec2::new(x1, y1),
        }
    }

    fn tile(x: i32, y: i32) -> TileCoord {
        TileCoord { x, y }
    }

    #[test]
    fn negative_pixels_round_down() {
        let at = |x, y| TileCoord::containing(IVec2::new(x, y), SIZE);
        assert_eq!(at(0, 255), tile(0, 0));
        assert_eq!(at(256, -1), tile(1, -1));
        assert_eq!(at(-256, -257), tile(-1, -2));
        assert_eq!(at(i32::MIN, i32::MAX), tile(-8_388_608, 8_388_607));
    }

    #[test]
    fn tiles_exclude_the_far_edge() {
        let tiles = |r: IRect| r.tiles(SIZE).collect::<Vec<_>>();
        assert_eq!(tiles(rect(0, 0, 256, 256)), [tile(0, 0)]);
        assert_eq!(
            tiles(rect(-1, 0, 257, 1)),
            [tile(-1, 0), tile(0, 0), tile(1, 0)]
        );
        assert_eq!(tiles(rect(0, 255, 1, 257)), [tile(0, 0), tile(0, 1)]);
    }

    #[test]
    fn empty_or_inverted_rects_have_no_tiles() {
        assert_eq!(rect(5, 5, 5, 9).tiles(SIZE).count(), 0);
        assert_eq!(rect(9, 9, 1, 1).tiles(SIZE).count(), 0);
        assert_eq!(rect(0, 0, i32::MIN, i32::MIN).tiles(SIZE).count(), 0);
    }

    #[test]
    fn touching_rects_do_not_intersect() {
        let a = rect(0, 0, 10, 10);
        assert_eq!(a.intersect(rect(10, 0, 20, 10)), None);
        assert_eq!(a.intersect(rect(-5, 4, 6, 30)), Some(rect(0, 4, 6, 10)));
    }
}
