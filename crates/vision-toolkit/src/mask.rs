use tool_api::{Point, Region};

/// Which pixels of an image lie inside a region.
///
/// A pixel counts when its center, `(x + 0.5, y + 0.5)`, is inside the region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    inside: Vec<bool>,
}

impl Mask {
    /// The mask of a region on an image of the given size.
    pub fn from_region(region: &Region, width: u32, height: u32) -> Self {
        let mut inside = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let center = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                inside.push(region.contains(center));
            }
        }
        Self {
            width,
            height,
            inside,
        }
    }

    /// A mask that holds every pixel.
    pub fn all(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            inside: vec![true; width as usize * height as usize],
        }
    }

    /// Whether pixel `(x, y)` is inside. Pixels outside the image are not.
    pub fn contains(&self, x: u32, y: u32) -> bool {
        x < self.width
            && y < self.height
            && self
                .inside
                .get(y as usize * self.width as usize + x as usize)
                .copied()
                .unwrap_or(false)
    }

    /// Number of pixels inside.
    pub fn count(&self) -> usize {
        self.inside.iter().filter(|inside| **inside).count()
    }
}

#[cfg(test)]
mod tests {
    use tool_api::Rect;

    use super::*;

    #[test]
    fn a_rectangle_selects_whole_pixels() {
        let region = Region::Rect(Rect::axis_aligned(1.0, 1.0, 2.0, 2.0));
        let mask = Mask::from_region(&region, 4, 4);
        assert_eq!(mask.count(), 4);
        assert!(mask.contains(1, 1));
        assert!(mask.contains(2, 2));
        assert!(!mask.contains(0, 0));
        assert!(!mask.contains(3, 3));
        assert!(!mask.contains(9, 9));
    }

    #[test]
    fn all_holds_every_pixel() {
        assert_eq!(Mask::all(3, 2).count(), 6);
    }
}
