//! `screencap -p` output to an MCP image: decode, area-average downscale, re-encode as RGB PNG.

pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub fn decode_png(bytes: &[u8]) -> Result<Rgba, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = dec.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let mut buf = vec![0; r.output_buffer_size().ok_or("image too large")?];
    let info = r
        .next_frame(&mut buf)
        .map_err(|e| format!("bad PNG: {e}"))?;
    let (w, h) = (info.width, info.height);
    let px = w as usize * h as usize;
    let data = match info.color_type {
        png::ColorType::Rgba => buf[..px * 4].to_vec(),
        png::ColorType::Rgb => buf[..px * 3]
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2]
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Indexed => return Err("indexed PNG is not supported".into()),
    };
    Ok(Rgba {
        width: w,
        height: h,
        data,
    })
}

impl Rgba {
    pub fn fit(self, max_side: u32) -> Rgba {
        let (w, h) = (self.width, self.height);
        let long = w.max(h);
        if max_side == 0 || long <= max_side {
            return self;
        }
        let nw = ((w as u64 * max_side as u64 + long as u64 / 2) / long as u64).max(1) as u32;
        let nh = ((h as u64 * max_side as u64 + long as u64 / 2) / long as u64).max(1) as u32;
        let mut out = vec![255u8; nw as usize * nh as usize * 4];
        for dy in 0..nh as u64 {
            let ya = (dy * h as u64 / nh as u64) as usize;
            let yb = (((dy + 1) * h as u64).div_ceil(nh as u64) as usize).clamp(ya + 1, h as usize);
            for dx in 0..nw as u64 {
                let xa = (dx * w as u64 / nw as u64) as usize;
                let xb =
                    (((dx + 1) * w as u64).div_ceil(nw as u64) as usize).clamp(xa + 1, w as usize);
                let mut acc = [0u32; 3];
                for sy in ya..yb {
                    for sx in xa..xb {
                        let p = (sy * w as usize + sx) * 4;
                        acc[0] += self.data[p] as u32;
                        acc[1] += self.data[p + 1] as u32;
                        acc[2] += self.data[p + 2] as u32;
                    }
                }
                let n = ((yb - ya) * (xb - xa)) as u32;
                let o = (dy as usize * nw as usize + dx as usize) * 4;
                out[o] = (acc[0] / n) as u8;
                out[o + 1] = (acc[1] / n) as u8;
                out[o + 2] = (acc[2] / n) as u8;
            }
        }
        Rgba {
            width: nw,
            height: nh,
            data: out,
        }
    }

    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let rgb: Vec<u8> = self
            .data
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, self.width, self.height);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&rgb).map_err(|e| e.to_string())?;
        }
        Ok(buf)
    }

    /// True when every sampled pixel is black: a protected screen (FLAG_SECURE) or a failed capture.
    pub fn looks_blank(&self) -> bool {
        let step = (self.data.len() / 4 / 4096).max(1);
        self.data
            .chunks_exact(4)
            .step_by(step)
            .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
    }
}

/// A solid-colour RGBA PNG, for tests and the `--mock` phone.
pub fn solid_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = Rgba {
        width: w,
        height: h,
        data: (0..w as usize * h as usize)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect(),
    };
    img.to_png().expect("encode")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_fit() {
        let p = solid_png(200, 400, [10, 20, 30]);
        let img = decode_png(&p).unwrap();
        assert_eq!((img.width, img.height), (200, 400));
        let small = img.fit(100);
        assert_eq!((small.width, small.height), (50, 100));
        assert_eq!(&small.data[..3], &[10, 20, 30]);
        assert!(!small.looks_blank());
        assert!(decode_png(&solid_png(64, 64, [0, 0, 0]))
            .unwrap()
            .looks_blank());
    }

    #[test]
    fn rejects_non_png() {
        assert!(decode_png(b"not a png").is_err());
    }
}
