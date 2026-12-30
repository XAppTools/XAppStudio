//! Iced mouse positions and widget sizes are both DPI-independent.
use iced::{Point, Size};
#[derive(Clone, Copy)]
pub struct Pointer {
    pub position: Point,
    pub pixel: [f64; 2],
}

#[derive(Clone, Copy)]
pub struct Viewport {
    pub size: Size,
    pub offset: Point,
    pixels: Size,
}
impl Viewport {
    pub fn fit(bounds: Size, w: u32, h: u32) -> Self {
        let pixels = Size::new(w as f32, h as f32);
        let factor = (bounds.width / pixels.width).min(bounds.height / pixels.height);
        let size = Size::new(pixels.width * factor, pixels.height * factor);
        Self {
            size,
            offset: Point::new(
                (bounds.width - size.width) / 2.,
                (bounds.height - size.height) / 2.,
            ),
            pixels,
        }
    }
    pub fn pointer(self, p: Point) -> Option<Pointer> {
        let u = (p.x - self.offset.x) / self.size.width;
        let v = (p.y - self.offset.y) / self.size.height;
        if !(0.0..1.).contains(&u) || !(0.0..1.).contains(&v) {
            return None;
        }
        let pixel = [u * self.pixels.width, v * self.pixels.height];
        Some(Pointer {
            position: p,
            pixel: pixel.map(f64::from),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retina_rotation_and_letterbox() {
        let bounds = Size::new(900., 900.);
        let portrait = Viewport::fit(bounds, 750, 1334);
        assert!(portrait.pointer(Point::new(0., 450.)).is_none());
        let center = Point::new(450., 450.);
        let p = portrait.pointer(center).unwrap().pixel;
        assert!((p[0] - 375.).abs() < 0.001 && (p[1] - 667.).abs() < 0.001);
        let landscape = Viewport::fit(bounds, 1334, 750);
        assert!(landscape.pointer(Point::new(450., 0.)).is_none());
        let q = landscape.pointer(center).unwrap().pixel;
        assert!((q[0] - p[1]).abs() < 0.001 && (q[1] - p[0]).abs() < 0.001);
        let hover = portrait.pointer(center).unwrap();
        assert_eq!(hover.position, center);
        assert!(portrait.pointer(Point::ORIGIN).is_none());
    }
}
