use super::*;
use nf_config::{GrounderConfig, ZoomConfig, ZoomMode};
use nf_testkit::{MockOpenAi, MockReply};
use serde_json::Value;

fn blank(w: u32, h: u32) -> DynamicImage {
    DynamicImage::new_rgb8(w, h)
}

fn cfg(url: &str, mode: ZoomMode) -> GrounderConfig {
    let mut c = GrounderConfig::default();
    c.host.base_url = url.to_string();
    c.host.retries = 0;
    c.zoom = ZoomConfig {
        mode,
        ..ZoomConfig::default()
    };
    c
}

#[test]
fn parses_json_and_loose_replies() {
    assert_eq!(parse_point(r#"{"x":498,"y":628}"#), Some((498.0, 628.0)));
    assert_eq!(parse_point(r#"{"y": 40, "x": 12}"#), Some((12.0, 40.0)));
    assert_eq!(parse_point("(1200, -5)"), Some((1000.0, 0.0)));
    assert_eq!(parse_point("click at 10 20."), Some((10.0, 20.0)));
    assert_eq!(parse_point("no coordinates"), None);
    assert_eq!(parse_point(r#"{"x": 7}"#), None);
}

#[test]
fn pixel_fitting() {
    // A 1920x1080 screenshot is shrunk to the budget, sides multiples of 32.
    let (w, h) = fit_pixels(1920, 1080, MAX_PIXELS);
    assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
    assert_eq!((w % 32, h % 32), (0, 0));
    // A small image is never scaled up by fit, but a crop is scaled up by fill.
    assert_eq!(fit_pixels(320, 192, MAX_PIXELS), (320, 192));
    let (cw, ch) = fill_pixels(480, 270, MAX_PIXELS);
    assert!(u64::from(cw) * u64::from(ch) > MAX_PIXELS * 9 / 10);
    assert!(u64::from(cw) * u64::from(ch) <= MAX_PIXELS);
}

#[test]
fn crop_is_clamped_and_centred() {
    let w = crop_window(1000, 800, Point { x: 500.0, y: 400.0 }, 0.5, 256);
    assert_eq!(
        w,
        Window {
            x0: 250,
            y0: 200,
            x1: 750,
            y1: 600
        }
    );
    // Near the top-left corner the window slides inside the image.
    let w = crop_window(1000, 800, Point { x: 10.0, y: 5.0 }, 0.5, 256);
    assert_eq!((w.x0, w.y0, w.width(), w.height()), (0, 0, 500, 400));
    // Near the bottom-right corner too.
    let w = crop_window(1000, 800, Point { x: 999.0, y: 799.0 }, 0.25, 256);
    assert_eq!((w.x1, w.y1, w.width(), w.height()), (1000, 800, 256, 256));
    // A tiny image gives the whole image.
    let w = crop_window(200, 100, Point { x: 50.0, y: 50.0 }, 0.25, 256);
    assert_eq!((w.x0, w.y0, w.x1, w.y1), (0, 0, 200, 100));
}

#[test]
fn map_back_round_trip() {
    let win = Window {
        x0: 250,
        y0: 200,
        x1: 750,
        y1: 600,
    };
    let p = map_back((500.0, 500.0), win);
    assert_eq!((p.x, p.y), (500.0, 400.0));
    let p = map_back((0.0, 1000.0), win);
    assert_eq!((p.x, p.y), (250.0, 600.0));
}

#[test]
fn gate_accepts_only_disagreeing_zoom_points() {
    let first = Point { x: 100.0, y: 100.0 };
    let near = Point { x: 104.0, y: 102.0 };
    let far = Point { x: 180.0, y: 140.0 };
    let mut z = ZoomConfig {
        mode: ZoomMode::Gated,
        ..ZoomConfig::default()
    };
    assert!(!accept_zoom(&z, first, near, 1000, 800));
    assert!(accept_zoom(&z, first, far, 1000, 800));
    z.mode = ZoomMode::Always;
    assert!(accept_zoom(&z, first, near, 1000, 800));
    z.mode = ZoomMode::Off;
    assert!(!accept_zoom(&z, first, far, 1000, 800));
}

fn prompt_texts(reqs: &[Value]) -> Vec<String> {
    reqs.iter()
        .map(|r| {
            r["messages"][0]["content"][1]["text"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn off_makes_one_call_on_the_full_image() {
    let mock = MockOpenAi::start().await;
    mock.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Off)).unwrap();
    let r = g
        .ground(&blank(1200, 800), "Close the window")
        .await
        .unwrap();
    assert_eq!((r.point.x, r.point.y), (600.0, 200.0));
    assert_eq!(r.passes, 1);
    assert!(r.window.is_none() && !r.zoom_used);
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 1);
    assert!(prompt_texts(&reqs)[0].ends_with("Close the window"));
    assert_eq!(reqs[0]["temperature"], 0.0);
}

#[tokio::test]
async fn always_uses_the_zoom_point_mapped_back() {
    let mock = MockOpenAi::start().await;
    mock.push(MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    mock.push(MockReply::Text(r#"{"x":600,"y":300}"#.into()));
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Always)).unwrap();
    let r = g.ground(&blank(1000, 800), "Pause").await.unwrap();
    assert_eq!((r.first.x, r.first.y), (500.0, 400.0));
    // Window 250..750 x 200..600; zoom point 600/1000 and 300/1000 of 500x400.
    assert_eq!(
        r.window,
        Some(Window {
            x0: 250,
            y0: 200,
            x1: 750,
            y1: 600
        })
    );
    assert_eq!((r.point.x, r.point.y), (550.0, 320.0));
    assert!(r.zoom_used);
    assert_eq!(r.passes, 2);
    assert_eq!(mock.requests().len(), 2);
}

#[tokio::test]
async fn gated_keeps_the_first_point_when_passes_agree() {
    let mock = MockOpenAi::start().await;
    mock.push(MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    // Maps back to (250 + 0.502 * 500, 200 + 0.5 * 400) = (501, 400): 1 px from the first point.
    mock.push(MockReply::Text(r#"{"x":502,"y":500}"#.into()));
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Gated)).unwrap();
    let r = g.ground(&blank(1000, 800), "Pause").await.unwrap();
    assert!(!r.zoom_used);
    assert_eq!((r.point.x, r.point.y), (500.0, 400.0));
    assert_eq!(r.passes, 2);
}

#[tokio::test]
async fn unparsable_reply_is_an_error() {
    let mock = MockOpenAi::start().await;
    mock.push(MockReply::Text("I cannot see that".into()));
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Off)).unwrap();
    let e = g.ground(&blank(640, 480), "x").await.unwrap_err();
    assert!(matches!(e, GrounderError::NoPoint(_)));
}

/// Replies recorded from the laptop host (Holo-3.1-4B) on real GUIrilla screenshots, with the point the
/// Python study (`evals/grounding_zoom`) computed from them. Screenshots are blank here: only sizes matter
/// for the mapping.
#[tokio::test]
async fn recorded_replies_map_like_the_python_study() {
    let fixture: Value =
        serde_json::from_str(include_str!("../tests/fixtures/zoom_recorded.json")).unwrap();
    for case in fixture.as_array().unwrap() {
        let mock = MockOpenAi::start().await;
        mock.push(MockReply::Text(case["p1_text"].as_str().unwrap().into()));
        mock.push(MockReply::Text(case["z_text"].as_str().unwrap().into()));
        let mut c = cfg(&mock.base_url(), ZoomMode::Always);
        c.zoom.fraction = case["fraction"].as_f64().unwrap() as f32;
        let g = Grounder::new(&c).unwrap();
        let w = case["width"].as_u64().unwrap() as u32;
        let h = case["height"].as_u64().unwrap() as u32;
        let r = g.ground(&blank(w, h), "recorded").await.unwrap();
        let want = case["z_pt"].as_array().unwrap();
        // Python and Rust round the crop window the same way; allow half a pixel for float order.
        assert!(
            (r.point.x - want[0].as_f64().unwrap()).abs() < 0.6,
            "{case}: {r:?}"
        );
        assert!(
            (r.point.y - want[1].as_f64().unwrap()).abs() < 0.6,
            "{case}: {r:?}"
        );
        let win = case["window"].as_array().unwrap();
        assert_eq!(u64::from(r.window.unwrap().x0), win[0].as_u64().unwrap());
        assert_eq!(u64::from(r.window.unwrap().y1), win[3].as_u64().unwrap());
    }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    blank(w, h)
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}

#[tokio::test]
async fn the_second_pass_reports_agreement() {
    let mock = MockOpenAi::start().await;
    // Maps back to (250 + 0.502 * 500, 200 + 0.5 * 400) = (501, 400)
    mock.push(MockReply::Text(r#"{"x":502,"y":500}"#.into()));
    // zoom is off in the config: the check still runs
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Off)).unwrap();
    let first = Point { x: 500.0, y: 400.0 };
    let v = g
        .verify_encoded(&png(1000, 800), "Pause", first, 0.03)
        .await
        .unwrap();
    assert!(v.agree && v.distance < 0.002);
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test]
async fn passes_that_disagree_are_reported() {
    let mock = MockOpenAi::start().await;
    mock.push(MockReply::Text(r#"{"x":900,"y":100}"#.into()));
    let g = Grounder::new(&cfg(&mock.base_url(), ZoomMode::Off)).unwrap();
    let first = Point { x: 500.0, y: 400.0 };
    let v = g
        .verify_encoded(&png(1000, 800), "Pause", first, 0.03)
        .await
        .unwrap();
    assert!(!v.agree);
    assert!(v.distance > 0.1);
}

#[tokio::test]
async fn the_words_stand_where_the_setting_says_and_behind_the_picture_by_default() {
    for (place, want) in [
        (None, vec!["image_url", "text"]),
        (Some("before"), vec!["text", "image_url"]),
        (Some("both"), vec!["text", "image_url", "text"]),
    ] {
        let mock = MockOpenAi::start().await;
        mock.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
        let mut c = cfg(&mock.base_url(), ZoomMode::Off);
        if let Some(p) = place {
            c.words = nf_config::WordsPlace::named(p).unwrap();
        }
        let g = Grounder::new(&c).unwrap();
        g.ground(&blank(640, 400), "Close").await.unwrap();
        let sent = mock.requests()[0]["messages"][0]["content"].clone();
        let kinds: Vec<&str> = sent
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, want);
    }
    assert!(nf_config::WordsPlace::named("sideways").is_none());
}
