//! An RGB image and the few operations the board code needs.

use crate::grid::Rect;

/// An RGB image, row major, 3 bytes a pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// `w * h * 3` bytes.
    pub data: Vec<u8>,
}

impl Pixels {
    /// A solid image.
    pub fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Pixels {
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        for _ in 0..w * h {
            data.extend_from_slice(&rgb);
        }
        Pixels { w, h, data }
    }

    /// Decode a PNG or JPEG.
    pub fn decode(bytes: &[u8]) -> Result<Pixels, String> {
        let img = image::load_from_memory(bytes).map_err(|e| format!("not an image: {e}"))?;
        let rgb = img.to_rgb8();
        Ok(Pixels {
            w: rgb.width(),
            h: rgb.height(),
            data: rgb.into_raw(),
        })
    }

    /// Encode as PNG.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        if let Some(img) = image::RgbImage::from_raw(self.w, self.h, self.data.clone()) {
            let _ = image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png);
        }
        out.into_inner()
    }

    /// The colour at a pixel (clamped to the image).
    pub fn get(&self, x: u32, y: u32) -> [u8; 3] {
        let x = x.min(self.w.saturating_sub(1));
        let y = y.min(self.h.saturating_sub(1));
        let i = ((y * self.w + x) * 3) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    /// The share of sampled pixels (a grid of about 64 by 64 points) whose colour differs from
    /// `other` by more than `step` in some channel, 0 to 1. 1 when the sizes differ.
    pub fn changed_share(&self, other: &Pixels, step: u8) -> f64 {
        if self.w != other.w || self.h != other.h || self.w == 0 || self.h == 0 {
            return 1.0;
        }
        let (sx, sy) = ((self.w / 64).max(1), (self.h / 64).max(1));
        let (mut n, mut d) = (0u32, 0u32);
        let mut y = 0;
        while y < self.h {
            let mut x = 0;
            while x < self.w {
                let (a, b) = (self.get(x, y), other.get(x, y));
                n += 1;
                if (0..3).any(|k| a[k].abs_diff(b[k]) > step) {
                    d += 1;
                }
                x += sx;
            }
            y += sy;
        }
        f64::from(d) / f64::from(n.max(1))
    }

    /// Set a pixel (ignored outside the image).
    pub fn put(&mut self, x: i64, y: i64, rgb: [u8; 3]) {
        if x < 0 || y < 0 || x >= i64::from(self.w) || y >= i64::from(self.h) {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 3) as usize;
        self.data[i..i + 3].copy_from_slice(&rgb);
    }

    /// Fill a rectangle.
    pub fn fill(&mut self, r: Rect, rgb: [u8; 3]) {
        for y in r.y.floor() as i64..(r.y + r.h).ceil() as i64 {
            for x in r.x.floor() as i64..(r.x + r.w).ceil() as i64 {
                self.put(x, y, rgb);
            }
        }
    }

    /// Pixel bounds `x0, y0, x1, y1` (end exclusive) of a rectangle, clamped to the image.
    pub fn bounds(&self, r: Rect) -> (u32, u32, u32, u32) {
        let c = |v: f64, max: u32| v.round().clamp(0.0, f64::from(max)) as u32;
        (
            c(r.x, self.w),
            c(r.y, self.h),
            c(r.x + r.w, self.w),
            c(r.y + r.h, self.h),
        )
    }

    /// Mean colour of a rectangle, sampling every `stride` pixels.
    pub fn mean(&self, r: Rect, stride: u32) -> [f64; 3] {
        let (x0, y0, x1, y1) = self.bounds(r);
        let mut sum = [0.0; 3];
        let mut n = 0.0;
        let stride = stride.max(1);
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let p = self.get(x, y);
                for k in 0..3 {
                    sum[k] += f64::from(p[k]);
                }
                n += 1.0;
                x += stride;
            }
            y += stride;
        }
        if n == 0.0 {
            return [0.0; 3];
        }
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }
}

/// Brightness of a colour, 0 to 255.
pub fn luma(p: [u8; 3]) -> f64 {
    0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trips() {
        let mut p = Pixels::solid(6, 4, [10, 20, 30]);
        p.put(2, 1, [200, 100, 50]);
        let q = Pixels::decode(&p.to_png()).unwrap();
        assert_eq!(p, q);
        assert!(Pixels::decode(b"not an image").is_err());
    }

    #[test]
    fn mean_and_fill_stay_inside_the_image() {
        let mut p = Pixels::solid(10, 10, [0, 0, 0]);
        p.fill(Rect::new(-5.0, -5.0, 10.0, 10.0), [100, 100, 100]);
        assert_eq!(p.get(0, 0), [100, 100, 100]);
        assert_eq!(p.get(5, 5), [0, 0, 0]);
        let m = p.mean(Rect::new(0.0, 0.0, 10.0, 5.0), 1);
        assert!((m[0] - 50.0).abs() < 0.01, "{m:?}");
        assert_eq!(p.mean(Rect::new(50.0, 50.0, 5.0, 5.0), 1), [0.0; 3]);
        p.put(99, 99, [1, 1, 1]);
        assert!(luma([255, 255, 255]) > 254.0);
    }
}
