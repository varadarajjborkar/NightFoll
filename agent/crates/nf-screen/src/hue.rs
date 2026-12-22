//! Which of the things on the screen is the yellow one, read from the pixels.
//!
//! The tree knows where every card and button is and nothing of its colour; the screenshot knows
//! the colours. So the share of each element's pixels that has the colour is measured, and the
//! one that clearly has the most of it is the one that was meant. No model is asked.

use crate::Element;

/// Share of the pixels an element needs of the colour to be called so.
const ENOUGH: f64 = 0.06;
/// How many times more of the colour the winner has than the next one.
const CLEAR: f64 = 1.6;

/// Whether a pixel is what people call `colour`. `None` for a colour that is not known.
pub fn is_colour(colour: &str, [r, g, b]: [u8; 3]) -> Option<bool> {
    let (r, g, b) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let sat = if max > 0.0 { d / max } else { 0.0 };
    let hue = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-9 {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if (max - g).abs() < 1e-9 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let vivid = sat > 0.28 && max > 0.35;
    let within = |a: f64, z: f64| vivid && hue >= a && hue < z;
    Some(match colour {
        "red" => vivid && !(16.0..=342.0).contains(&hue) && sat > 0.45,
        "orange" => within(16.0, 40.0) && max > 0.6,
        "yellow" => within(40.0, 70.0) && max > 0.6,
        "green" => within(70.0, 170.0),
        "teal" | "cyan" | "turquoise" => within(160.0, 200.0),
        "blue" => within(195.0, 255.0),
        "purple" | "violet" => within(255.0, 300.0),
        "pink" => {
            vivid && (300.0..=342.0).contains(&hue) || (sat > 0.15 && max > 0.8 && hue > 325.0)
        }
        "brown" => sat > 0.35 && (0.2..0.62).contains(&max) && (10.0..45.0).contains(&hue),
        "black" => max < 0.18,
        "white" => min > 0.93,
        "grey" | "gray" => sat < 0.12 && (0.25..0.88).contains(&max),
        _ => return None,
    })
}

/// The refs of the elements that have `colour`, the one that has most of it first, with the share.
/// `pixel` gives the colour at a point of the screen, `None` outside of the picture.
pub fn shares(
    colour: &str,
    els: &[Element],
    pixel: impl Fn(i64, i64) -> Option<[u8; 3]>,
) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = els
        .iter()
        .filter(|e| e.enabled && e.is_actionable())
        .filter_map(|e| {
            let (x, y, w, h) = e.frame?;
            // A dot is seen as a colour, a whole page is not one.
            if w < 12 || h < 12 || w > 700 || h > 520 {
                return None;
            }
            let (mut hit, mut all) = (0u32, 0u32);
            let (sx, sy) = ((w / 24).max(1), (h / 24).max(1));
            let mut py = y + sy / 2;
            while py < y + h {
                let mut px = x + sx / 2;
                while px < x + w {
                    if let Some(c) = pixel(px, py) {
                        all += 1;
                        hit += u32::from(is_colour(colour, c)?);
                    }
                    px += sx;
                }
                py += sy;
            }
            (all > 40).then(|| (e.r#ref.clone(), f64::from(hit) / f64::from(all)))
        })
        .filter(|(_, s)| *s >= ENOUGH)
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// The element that clearly is of that colour, or the two or three that are it about equally.
/// Empty when nothing has the colour.
pub fn pick(
    colour: &str,
    els: &[Element],
    pixel: impl Fn(i64, i64) -> Option<[u8; 3]>,
) -> Vec<String> {
    let s = shares(colour, els, pixel);
    let Some((_, top)) = s.first() else {
        return Vec::new();
    };
    let frame = |r: &str| els.iter().find(|e| e.r#ref == r).and_then(|e| e.frame);
    let mut out: Vec<String> = Vec::new();
    for (r, v) in s.iter().take_while(|(_, v)| v * CLEAR > *top) {
        // What lies in the same place is the same thing.
        let apart = out.iter().all(|o| {
            frame(o).zip(frame(r)).is_none_or(|(a, b)| {
                b.0 + b.2 <= a.0 || a.0 + a.2 <= b.0 || b.1 + b.3 <= a.1 || a.1 + a.3 <= b.1
            })
        });
        if apart && *v > 0.0 {
            out.push(r.clone());
        }
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn colours_are_what_people_call_them() {
        for (c, p) in [
            ("yellow", [250, 220, 60]),
            ("yellow", [255, 235, 150]),
            ("orange", [245, 140, 40]),
            ("red", [220, 40, 40]),
            ("green", [60, 170, 90]),
            ("blue", [30, 90, 220]),
            ("purple", [130, 60, 200]),
            ("pink", [250, 150, 200]),
            ("grey", [150, 150, 152]),
        ] {
            assert_eq!(is_colour(c, p), Some(true), "{c}");
        }
        assert_eq!(is_colour("yellow", [255, 255, 255]), Some(false));
        assert_eq!(is_colour("yellow", [245, 140, 40]), Some(false));
        assert_eq!(is_colour("mauve", [1, 2, 3]), None);
    }

    #[test]
    fn the_yellow_card_is_the_one_with_the_yellow() {
        let els = parse_tree(
            "e1 Button \"Open work profile\" @100,100,200,240\n\
             e2 Button \"Open home profile\" @340,100,200,240\n\
             e3 Button \"More\" @500,110,24,24\n\
             e4 Button \"Open guest profile\" @580,100,200,240",
        );
        // White cards; a round picture in each: blue, yellow, grey.
        let at = |x: i64, y: i64| {
            let round = |cx: i64| (x - cx).pow(2) + (y - 200).pow(2) < 60 * 60;
            Some(if round(200) {
                [40, 100, 220]
            } else if round(440) {
                [250, 215, 70]
            } else if round(680) {
                [160, 160, 160]
            } else {
                [255, 255, 255]
            })
        };
        assert_eq!(pick("yellow", &els, at), ["e2"]);
        assert_eq!(pick("blue", &els, at), ["e1"]);
        assert!(pick("green", &els, at).is_empty());
        // Two of one colour are both named.
        let both = |x: i64, _: i64| {
            Some(if x < 540 {
                [250, 215, 70]
            } else {
                [255, 255, 255]
            })
        };
        assert_eq!(pick("yellow", &els, both).len(), 2);
    }
}
