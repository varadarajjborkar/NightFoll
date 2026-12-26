//! Vision grounder client with optional test-time zoom.
//!
//! The grounder (Holo-3.1-4B behind an OpenAI-compatible host) is asked for one click point in a
//! `[0, 1000]` space. Small targets are often missed on the first pass because the whole screenshot is
//! squeezed into about one megapixel. Zoom fixes that without training: after the first pass the
//! screenshot is cropped around the predicted point, the crop is scaled up to the same pixel budget,
//! the model is asked again, and the second point is mapped back to full-image pixels.
//!
//! Modes ([`ZoomMode`]):
//! - `off`: one pass (the default).
//! - `always`: first pass plus one zoom pass, the zoom point wins.
//! - `gated`: first pass plus one zoom pass, but the zoom point is used only when it moved the click by
//!   more than `gate` of the image diagonal (the two passes disagree); otherwise the first point stands.
//!
//! Every pure step (prompt, parsing, crop geometry, mapping back) is a plain function and unit tested.
//! The model call goes through `nf_planner::ChatClient`, so retries, timeouts and the thinking switch
//! behave like the planner's.

use base64::Engine;
use image::{imageops::FilterType, DynamicImage, GenericImageView};
use nf_config::{GrounderConfig, PlannerConfig, WordsPlace, ZoomConfig, ZoomMode};
use nf_planner::{ChatClient, PlannerError};
use serde_json::{json, Value};
use std::io::Cursor;
use std::time::{Duration, Instant};

/// Pixel budget of one model input, the same cap the grounder was trained and evaluated with.
pub const MAX_PIXELS: u64 = 1_003_520;

/// Failure of one grounding request.
#[derive(Debug, thiserror::Error)]
pub enum GrounderError {
    /// The model host failed.
    #[error("grounder host: {0}")]
    Host(#[from] PlannerError),
    /// The reply held no usable point.
    #[error("no click point in the grounder reply: {0:?}")]
    NoPoint(String),
    /// The image could not be encoded.
    #[error("cannot encode the image: {0}")]
    Image(String),
    /// The screenshot is empty.
    #[error("empty screenshot")]
    EmptyImage,
}

/// A click point in full-image pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Pixels from the left edge.
    pub x: f64,
    /// Pixels from the top edge.
    pub y: f64,
}

/// An integer pixel rectangle, `x1` and `y1` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Left.
    pub x0: u32,
    /// Top.
    pub y0: u32,
    /// Right (exclusive).
    pub x1: u32,
    /// Bottom (exclusive).
    pub y1: u32,
}

impl Window {
    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.x1 - self.x0
    }
    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.y1 - self.y0
    }
}

/// What a grounding call did.
#[derive(Debug, Clone, PartialEq)]
pub struct Grounded {
    /// The point to click, in full-image pixels.
    pub point: Point,
    /// The first-pass point.
    pub first: Point,
    /// The crop used by the zoom pass, if one ran.
    pub window: Option<Window>,
    /// Model calls made (1 or 2).
    pub passes: u32,
    /// True when the zoom point replaced the first point.
    pub zoom_used: bool,
    /// Total wall time of all passes.
    pub elapsed: Duration,
    /// Confidence of the first pass: mean probability of its coordinate digits, when the server
    /// returned log probabilities. About 0.37 is the median on GUIrilla; see
    /// `docs/design/pointer-precision.md` section 2a.
    pub confidence: Option<f64>,
}

/// The result of a second pass over a first-pass point.
#[derive(Debug, Clone, PartialEq)]
pub struct Verified {
    /// The second-pass point in full-image pixels.
    pub second: Point,
    /// Distance between the passes as a fraction of the image diagonal.
    pub distance: f64,
    /// The passes are within the allowed distance.
    pub agree: bool,
    /// Wall time of the second pass.
    pub elapsed: Duration,
}

/// A JPEG of `bytes` (any decodable image) scaled down so its longest side is at most `max_side`,
/// for debug records. `None` when the image cannot be decoded or encoded.
pub fn downscale_jpeg(bytes: &[u8], max_side: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = img.dimensions();
    let long = w.max(h).max(1);
    let img = if long > max_side {
        let k = f64::from(max_side) / f64::from(long);
        img.resize_exact(
            ((f64::from(w) * k).round() as u32).max(1),
            ((f64::from(h) * k).round() as u32).max(1),
            FilterType::Triangle,
        )
    } else {
        img
    };
    let mut buf = Cursor::new(Vec::new());
    let rgb = img.to_rgb8();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 70);
    rgb.write_with_encoder(enc).ok()?;
    Some(buf.into_inner())
}

/// The localizer prompt used in training and evaluation (`ml/train/nf_train/prompts.py`).
pub fn ground_prompt(instruction: &str) -> String {
    const SCHEMA: &str = "{'properties': {'x': {'description': 'X coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, 'title': 'X', 'type': 'integer'}, 'y': {'description': 'Y coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, 'title': 'Y', 'type': 'integer'}}, 'required': ['x', 'y'], 'title': 'VisualLocalizerOutput', 'type': 'object'}";
    format!(
        "Localize an element on the GUI image according to the provided target and output a click position.\n * You must output a valid JSON following the format: {SCHEMA}\n Your target is:\n{instruction}"
    )
}

/// Point in `[0, 1000]` space from `{"x":..,"y":..}` or, failing that, the first two numbers.
pub fn parse_point(text: &str) -> Option<(f64, f64)> {
    let nums = |s: &str| -> Vec<f64> {
        let mut out = Vec::new();
        let mut cur = String::new();
        for ch in s.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_digit()
                || (ch == '.' && !cur.is_empty())
                || (ch == '-' && cur.is_empty())
            {
                cur.push(ch);
            } else {
                if let Ok(v) = cur.parse::<f64>() {
                    out.push(v);
                }
                cur.clear();
            }
        }
        out
    };
    let after = |key: &str| -> Option<f64> {
        let i = text.find(&format!("\"{key}\""))?;
        nums(&text[i + key.len() + 2..]).first().copied()
    };
    if let (Some(x), Some(y)) = (after("x"), after("y")) {
        return Some((x.clamp(0.0, 1000.0), y.clamp(0.0, 1000.0)));
    }
    let n = nums(text);
    (n.len() >= 2).then(|| (n[0].clamp(0.0, 1000.0), n[1].clamp(0.0, 1000.0)))
}

/// Same aspect, area at most `max_pixels`, sides multiples of 32; never scales up.
pub fn fit_pixels(w: u32, h: u32, max_pixels: u64) -> (u32, u32) {
    let scale = (max_pixels as f64 / (f64::from(w) * f64::from(h)))
        .sqrt()
        .min(1.0);
    snap32(f64::from(w) * scale, f64::from(h) * scale)
}

/// Same aspect, area close to `target_pixels` (scales up or down), sides multiples of 32.
pub fn fill_pixels(w: u32, h: u32, target_pixels: u64) -> (u32, u32) {
    let scale = (target_pixels as f64 / (f64::from(w) * f64::from(h))).sqrt();
    snap32(f64::from(w) * scale, f64::from(h) * scale)
}

fn snap32(w: f64, h: f64) -> (u32, u32) {
    let f = |v: f64| ((v as u32) / 32 * 32).max(32);
    (f(w), f(h))
}

/// Crop window of `frac` of each image side (at least `min_px`, at most the image) centred on `c` and
/// clamped inside the image.
pub fn crop_window(width: u32, height: u32, c: Point, frac: f32, min_px: u32) -> Window {
    let side = |full: u32, centre: f64| -> (u32, u32) {
        let len = ((f64::from(full) * f64::from(frac)).round() as u32)
            .max(min_px)
            .min(full);
        let start = (centre - f64::from(len) / 2.0)
            .round()
            .clamp(0.0, f64::from(full - len)) as u32;
        (start, start + len)
    };
    let (x0, x1) = side(width, c.x);
    let (y0, y1) = side(height, c.y);
    Window { x0, y0, x1, y1 }
}

fn inside_window(p: Point, win: Window) -> bool {
    p.x >= f64::from(win.x0)
        && p.x <= f64::from(win.x1)
        && p.y >= f64::from(win.y0)
        && p.y <= f64::from(win.y1)
}

/// Map a `[0, 1000]` point of an image that shows `win` back to full-image pixels.
pub fn map_back(p: (f64, f64), win: Window) -> Point {
    Point {
        x: f64::from(win.x0) + p.0 / 1000.0 * f64::from(win.width()),
        y: f64::from(win.y0) + p.1 / 1000.0 * f64::from(win.height()),
    }
}

/// Whether the zoom point should replace the first point under `cfg`.
pub fn accept_zoom(cfg: &ZoomConfig, first: Point, zoom: Point, width: u32, height: u32) -> bool {
    match cfg.mode {
        ZoomMode::Off => false,
        ZoomMode::Always => true,
        ZoomMode::Gated => {
            let diag = f64::from(width).hypot(f64::from(height));
            (zoom.x - first.x).hypot(zoom.y - first.y) > f64::from(cfg.gate) * diag
        }
    }
}

fn encode_jpeg(img: &DynamicImage) -> Result<String, GrounderError> {
    let mut buf = Cursor::new(Vec::new());
    let rgb = img.to_rgb8();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 95);
    rgb.write_with_encoder(enc)
        .map_err(|e| GrounderError::Image(e.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

/// The grounder client.
#[derive(Debug, Clone)]
pub struct Grounder {
    client: ChatClient,
    zoom: ZoomConfig,
    words: WordsPlace,
}

impl Grounder {
    /// Build from the grounder section of the config (temperature 0, no thinking, short replies).
    pub fn new(cfg: &GrounderConfig) -> Result<Self, GrounderError> {
        let planner_cfg = PlannerConfig {
            host: cfg.host.clone(),
            thinking: false,
            temperature: 0.0,
            max_tokens: 48,
            stream: false,
            ..PlannerConfig::default()
        };
        Ok(Self {
            client: ChatClient::new(&planner_cfg)?.with_logprobs(),
            zoom: cfg.zoom.clone(),
            words: cfg.words,
        })
    }

    /// The zoom settings in force.
    pub fn zoom(&self) -> &ZoomConfig {
        &self.zoom
    }

    fn message(&self, b64: &str, instruction: &str) -> Value {
        let picture = json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{b64}")}});
        let words = json!({"type": "text", "text": ground_prompt(instruction)});
        let content = match self.words {
            WordsPlace::After => vec![picture, words],
            WordsPlace::Before => vec![words, picture],
            WordsPlace::Both => vec![words.clone(), picture, words],
        };
        json!({"role": "user", "content": content})
    }

    async fn ask(
        &self,
        img: &DynamicImage,
        instruction: &str,
    ) -> Result<(f64, f64), GrounderError> {
        Ok(self.ask_conf(img, instruction).await?.0)
    }

    /// One model call: the point in the model's 0..1000 frame and the confidence of its digits.
    async fn ask_conf(
        &self,
        img: &DynamicImage,
        instruction: &str,
    ) -> Result<((f64, f64), Option<f64>), GrounderError> {
        let r = self
            .client
            .complete(&[self.message(&encode_jpeg(img)?, instruction)], &[])
            .await?;
        let conf = r.digit_confidence();
        match parse_point(&r.content) {
            Some(p) => Ok((p, conf)),
            None => Err(GrounderError::NoPoint(r.content)),
        }
    }

    /// Same as [`Grounder::ground`] for an encoded image (PNG or JPEG) such as the `screen_capture` result.
    pub async fn ground_encoded(
        &self,
        bytes: &[u8],
        instruction: &str,
    ) -> Result<(Grounded, u32, u32), GrounderError> {
        let img =
            image::load_from_memory(bytes).map_err(|e| GrounderError::Image(e.to_string()))?;
        let (w, h) = img.dimensions();
        Ok((self.ground(&img, instruction).await?, w, h))
    }

    /// Second opinion on a first-pass point: crop around it (the zoom window of the config), ask
    /// again and report whether the two points are within `agree` of the image diagonal. Runs
    /// whatever the zoom mode; the caller keeps the first point and asks the user when the passes
    /// disagree (two passes that disagree mean at least one is wrong; see
    /// `docs/design/pointer-precision.md`). One model call.
    pub async fn verify_encoded(
        &self,
        bytes: &[u8],
        instruction: &str,
        first: Point,
        agree: f32,
    ) -> Result<Verified, GrounderError> {
        let img =
            image::load_from_memory(bytes).map_err(|e| GrounderError::Image(e.to_string()))?;
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Err(GrounderError::EmptyImage);
        }
        let started = Instant::now();
        let (second, _) = self.zoom_pass(&img, instruction, first).await?;
        let diag = f64::from(w).hypot(f64::from(h));
        let distance = (second.x - first.x).hypot(second.y - first.y) / diag.max(1.0);
        Ok(Verified {
            second,
            distance,
            agree: distance <= f64::from(agree),
            elapsed: started.elapsed(),
        })
    }

    /// Re-ground `instruction` on crops of each image side around a point, one model call per
    /// `(centre, fraction)` pair in order: the votes of the pointer cascade. A pass that fails is
    /// skipped; the points are in full-image pixels. Stops asking once `done(points so far, passes asked)` says the
    /// remaining passes cannot change the outcome. Each pass is a model call of seconds, so this is
    /// where a vote saves wall time.
    pub async fn vote_encoded_until(
        &self,
        bytes: &[u8],
        instruction: &str,
        crops: &[(Point, f32)],
        done: impl Fn(&[Point], usize) -> bool,
    ) -> Result<Vec<Point>, GrounderError> {
        let img =
            image::load_from_memory(bytes).map_err(|e| GrounderError::Image(e.to_string()))?;
        if img.dimensions().0 == 0 || img.dimensions().1 == 0 {
            return Err(GrounderError::EmptyImage);
        }
        let mut out = Vec::new();
        for (asked, (c, f)) in crops.iter().enumerate() {
            match self.crop_pass(&img, instruction, *c, *f).await {
                // an answer outside the crop it was shown is not a point on that crop
                Ok((p, win)) if inside_window(p, win) => out.push(p),
                Ok(_) => tracing::debug!("vote pass answered outside its crop"),
                Err(e) => tracing::debug!(error = %e, "vote pass failed"),
            }
            if done(&out, asked + 1) {
                tracing::debug!(asked = asked + 1, of = crops.len(), "vote decided early");
                break;
            }
        }
        Ok(out)
    }

    /// One look at a picture that already is the part to look at: brought to the size of a crop,
    /// asked once. The point is in the pixels of `bytes`, with the confidence of its digits.
    pub async fn look_encoded(
        &self,
        bytes: &[u8],
        instruction: &str,
    ) -> Result<(Point, Option<f64>), GrounderError> {
        let img =
            image::load_from_memory(bytes).map_err(|e| GrounderError::Image(e.to_string()))?;
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Err(GrounderError::EmptyImage);
        }
        let (cw, ch) = fill_pixels(w, h, MAX_PIXELS);
        let (p, conf) = self
            .ask_conf(&img.resize_exact(cw, ch, FilterType::Lanczos3), instruction)
            .await?;
        let whole = Window {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        };
        Ok((map_back(p, whole), conf))
    }

    async fn zoom_pass(
        &self,
        img: &DynamicImage,
        instruction: &str,
        first: Point,
    ) -> Result<(Point, Window), GrounderError> {
        self.crop_pass(img, instruction, first, self.zoom.fraction)
            .await
    }

    async fn crop_pass(
        &self,
        img: &DynamicImage,
        instruction: &str,
        first: Point,
        fraction: f32,
    ) -> Result<(Point, Window), GrounderError> {
        let (w, h) = img.dimensions();
        let win = crop_window(w, h, first, fraction, self.zoom.min_crop_px);
        let (cw, ch) = fill_pixels(win.width(), win.height(), MAX_PIXELS);
        let crop = img
            .crop_imm(win.x0, win.y0, win.width(), win.height())
            .resize_exact(cw, ch, FilterType::Lanczos3);
        Ok((map_back(self.ask(&crop, instruction).await?, win), win))
    }

    /// Ground `instruction` on a full screenshot and return the click point in its pixels.
    pub async fn ground(
        &self,
        screenshot: &DynamicImage,
        instruction: &str,
    ) -> Result<Grounded, GrounderError> {
        let started = Instant::now();
        let (w, h) = screenshot.dimensions();
        if w == 0 || h == 0 {
            return Err(GrounderError::EmptyImage);
        }
        let (fw, fh) = fit_pixels(w, h, MAX_PIXELS);
        let first_img = if (fw, fh) == (w, h) {
            screenshot.clone()
        } else {
            screenshot.resize_exact(fw, fh, FilterType::Lanczos3)
        };
        let (p1, confidence) = self.ask_conf(&first_img, instruction).await?;
        let first = map_back(
            p1,
            Window {
                x0: 0,
                y0: 0,
                x1: w,
                y1: h,
            },
        );
        if self.zoom.mode == ZoomMode::Off {
            return Ok(Grounded {
                point: first,
                first,
                window: None,
                passes: 1,
                zoom_used: false,
                elapsed: started.elapsed(),
                confidence,
            });
        }
        let (zoom, win) = self.zoom_pass(screenshot, instruction, first).await?;
        let used = accept_zoom(&self.zoom, first, zoom, w, h);
        tracing::debug!(?first, ?zoom, used, "grounder zoom");
        Ok(Grounded {
            point: if used { zoom } else { first },
            first,
            window: Some(win),
            passes: 2,
            zoom_used: used,
            elapsed: started.elapsed(),
            confidence,
        })
    }
}

#[cfg(test)]
mod tests;
