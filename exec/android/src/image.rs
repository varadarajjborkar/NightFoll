//! `screencap` output to an MCP image: decode, area-average downscale, re-encode as RGB PNG.
//! Raw `screencap` (no `-p`) is used first: the phone's own PNG encoder costs more than the USB
//! transfer of the raw frame (1.15 s against 2.5 s measured on a Galaxy M13).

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

/// Decode raw `screencap` output: a header of three (Android 9 and older) or four (Android 10 and
/// newer) little-endian u32 (width, height, pixel format, and on newer builds the data space),
/// then width x height x 4 bytes of RGBA. Only format 1 (RGBA 8888) is understood; anything else
/// is an error and the caller falls back to `screencap -p`.
pub fn decode_raw(bytes: &[u8]) -> Result<Rgba, String> {
    if bytes.len() < 12 {
        return Err("raw screencap is too short".into());
    }
    let u = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let (w, h, format) = (u(0), u(4), u(8));
    if format != 1 || w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("unsupported raw frame {w}x{h} format {format}"));
    }
    let need = w as usize * h as usize * 4;
    let header = match bytes.len().checked_sub(need) {
        Some(12) => 12,
        Some(16) => 16,
        _ => return Err("raw screencap size does not match its header".into()),
    };
    Ok(Rgba {
        width: w,
        height: h,
        data: bytes[header..].to_vec(),
    })
}

/// A raw `screencap` frame (16-byte header) of a solid colour with rectangles, for the fake phone.
pub fn rects_raw(w: u32, h: u32, bg: [u8; 3], rects: &[(u32, u32, u32, u32, [u8; 3])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + w as usize * h as usize * 4);
    for v in [w, h, 1u32, 1u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for y in 0..h {
        for x in 0..w {
            let c = rects
                .iter()
                .rev()
                .find(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3)
                .map_or(bg, |r| r.4);
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    out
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

/// A PNG of `w` x `h` in `bg` with filled rectangles `(x0, y0, x1, y1, rgb)` drawn in order.
pub fn rects_png(w: u32, h: u32, bg: [u8; 3], rects: &[(u32, u32, u32, u32, [u8; 3])]) -> Vec<u8> {
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let c = rects
                .iter()
                .rev()
                .find(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3)
                .map_or(bg, |r| r.4);
            data.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Rgba {
        width: w,
        height: h,
        data,
    }
    .to_png()
    .expect("encode")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_frames_decode_with_either_header_and_reject_the_rest() {
        let raw = rects_raw(4, 3, [1, 2, 3], &[(0, 0, 1, 1, [9, 9, 9])]);
        let img = decode_raw(&raw).unwrap();
        assert_eq!((img.width, img.height), (4, 3));
        assert_eq!(&img.data[..4], &[9, 9, 9, 255]);
        assert_eq!(&img.data[4..8], &[1, 2, 3, 255]);
        // the 12-byte header of older Android versions
        let mut old = raw[..12].to_vec();
        old.extend_from_slice(&raw[16..]);
        assert_eq!(decode_raw(&old).unwrap().data, img.data);
        assert!(decode_raw(&raw[..40]).is_err());
        let mut other = raw.clone();
        other[8] = 4; // pixel format 4 is not RGBA 8888
        assert!(decode_raw(&other).is_err());
        assert!(decode_raw(b"\x89PNG\r\n\x1a\n").is_err());
    }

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
