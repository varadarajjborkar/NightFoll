//! Pixel helpers for screen capture: BGRA buffers, box downscale, PNG
//! encoding and screenshot file names. Pure code, tested on every host.

/// A tightly packed BGRA image (the native order of GDI and Direct3D).
#[derive(Debug, Clone)]
pub struct Bgra {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Bgra {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), width as usize * height as usize * 4);
        Bgra { width, height, data }
    }

    /// Copy a sub-rectangle, clamped to the image bounds.
    pub fn crop(&self, x: i32, y: i32, w: u32, h: u32) -> Bgra {
        let x0 = x.clamp(0, self.width as i32) as u32;
        let y0 = y.clamp(0, self.height as i32) as u32;
        let w = w.min(self.width - x0);
        let h = h.min(self.height - y0);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for row in y0..y0 + h {
            let s = (row as usize * self.width as usize + x0 as usize) * 4;
            out.extend_from_slice(&self.data[s..s + w as usize * 4]);
        }
        Bgra { width: w, height: h, data: out }
    }

    /// Area-average downscale so the longer side is at most `max_side`.
    /// Returns the image unchanged when it already fits.
    pub fn fit(self, max_side: u32) -> Bgra {
        let (w, h) = (self.width, self.height);
        let long = w.max(h);
        if max_side == 0 || long <= max_side {
            return self;
        }
        let nw = ((w as u64 * max_side as u64 + long as u64 / 2) / long as u64).max(1) as u32;
        let nh = ((h as u64 * max_side as u64 + long as u64 / 2) / long as u64).max(1) as u32;
        let mut out = vec![0u8; nw as usize * nh as usize * 4];
        // precompute the source column span for every destination column
        let xs: Vec<(usize, usize)> = (0..nw as u64)
            .map(|dx| {
                let a = (dx * w as u64 / nw as u64) as usize;
                let b = (((dx + 1) * w as u64).div_ceil(nw as u64) as usize).clamp(a + 1, w as usize);
                (a, b)
            })
            .collect();
        for dy in 0..nh as u64 {
            let ya = (dy * h as u64 / nh as u64) as usize;
            let yb = (((dy + 1) * h as u64).div_ceil(nh as u64) as usize).clamp(ya + 1, h as usize);
            for (dx, &(xa, xb)) in xs.iter().enumerate() {
                let mut acc = [0u32; 3];
                for sy in ya..yb {
                    let row = sy * w as usize * 4;
                    for sx in xa..xb {
                        let p = row + sx * 4;
                        acc[0] += self.data[p] as u32;
                        acc[1] += self.data[p + 1] as u32;
                        acc[2] += self.data[p + 2] as u32;
                    }
                }
                let n = ((yb - ya) * (xb - xa)) as u32;
                let o = (dy as usize * nw as usize + dx) * 4;
                out[o] = (acc[0] / n) as u8;
                out[o + 1] = (acc[1] / n) as u8;
                out[o + 2] = (acc[2] / n) as u8;
                out[o + 3] = 255;
            }
        }
        Bgra { width: nw, height: nh, data: out }
    }

    /// Encode as an opaque 8-bit RGB PNG (alpha from the desktop is dropped).
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let mut rgb = Vec::with_capacity(self.width as usize * self.height as usize * 3);
        for px in self.data.chunks_exact(4) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, self.width, self.height);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.set_filter(png::Filter::Sub);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&rgb).map_err(|e| e.to_string())?;
        }
        Ok(buf)
    }

    /// True when every sampled pixel is black (a failed capture, for example
    /// a protected window), used to decide on a fallback.
    pub fn looks_blank(&self) -> bool {
        let step = (self.data.len() / 4 / 4096).max(1);
        self.data
            .chunks_exact(4)
            .step_by(step)
            .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
    }
}

/// Windows' own screenshot name: `Screenshot 2026-12-18 214500.png`.
pub fn screenshot_name(y: u16, mo: u16, d: u16, h: u16, mi: u16, s: u16) -> String {
    format!("Screenshot {y:04}-{mo:02}-{d:02} {h:02}{mi:02}{s:02}.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Bgra {
        Bgra::new(w, h, px.iter().copied().cycle().take(w as usize * h as usize * 4).collect())
    }

    #[test]
    fn fit_keeps_small_images() {
        let i = solid(100, 50, [1, 2, 3, 255]).fit(200);
        assert_eq!((i.width, i.height), (100, 50));
    }

    #[test]
    fn fit_scales_long_side_and_keeps_aspect() {
        let i = solid(2560, 1440, [10, 20, 30, 255]).fit(1280);
        assert_eq!((i.width, i.height), (1280, 720));
        assert_eq!(&i.data[..4], &[10, 20, 30, 255]);
        let j = solid(1000, 3000, [9, 9, 9, 255]).fit(1280);
        assert_eq!((j.width, j.height), (427, 1280));
    }

    #[test]
    fn fit_averages_blocks() {
        let mut d = Vec::new();
        for _ in 0..2 {
            d.extend_from_slice(&[0, 0, 0, 255, 200, 100, 50, 255]);
        }
        let i = Bgra::new(2, 2, d).fit(1);
        assert_eq!((i.width, i.height), (1, 1));
        assert_eq!(&i.data[..3], &[100, 50, 25]);
    }

    #[test]
    fn crop_clamps() {
        let i = solid(10, 10, [5, 5, 5, 255]).crop(8, 8, 10, 10);
        assert_eq!((i.width, i.height), (2, 2));
        let j = solid(10, 10, [5, 5, 5, 255]).crop(-3, -3, 4, 4);
        assert_eq!((j.width, j.height), (4, 4));
    }

    #[test]
    fn png_has_signature_and_swaps_channels() {
        let i = solid(4, 3, [1, 2, 3, 255]);
        let p = i.to_png().unwrap();
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        let dec = png::Decoder::new(std::io::Cursor::new(p));
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[..3], &[3, 2, 1]);
    }

    #[test]
    fn blank_detection() {
        assert!(solid(64, 64, [0, 0, 0, 255]).looks_blank());
        assert!(!solid(64, 64, [0, 0, 1, 255]).looks_blank());
    }

    #[test]
    fn screenshot_file_name() {
        assert_eq!(screenshot_name(2026, 12, 8, 9, 5, 7), "Screenshot 2026-12-08 090507.png");
    }
}
