//! The executor: one method per spec tool, all device access through the `Adb` trait.

use crate::adb::{sh_quote, Adb};
use crate::apps::{self, Resolved};
use crate::device::{self, Display};
use crate::image;
use crate::input;
use crate::keys;
use crate::result::{Out, ToolError, ToolResult};
use crate::secure;
use crate::state::{self, Book, Outcome, Probe, Stale};
use crate::uitree::{self, RefEntry, RenderOpts};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Args = Map<String, Value>;

/// How long a display read is reused by swipes and taps by coordinates.
const DISPLAY_TTL: Duration = Duration::from_secs(3);

/// Per-tool wall-clock budget. A tool that exceeds it returns `timeout`.
pub fn timeout_for(name: &str) -> Duration {
    let secs = match name {
        "app_open" | "app_focus" => 25,
        "ui_tree" => 30,
        "screen_capture" => 20,
        // holds and drags wait up to 10 s each (spec 0.3.0), plus the slow `input` start-up
        "ui_click" | "ui_drag" | "ui_key" | "ui_scroll" | "ui_swipe" | "ui_type" => 40,
        _ => 15,
    };
    Duration::from_secs(secs)
}

/// Tools that only read state. In dry-run mode they still run; every other tool is answered with
/// a description of what it would do.
pub fn is_read_only(name: &str) -> bool {
    matches!(
        name,
        "app_list_running" | "app_list_installed" | "device_info" | "ui_tree" | "screen_capture"
    )
}

pub fn dry_run() -> bool {
    std::env::var("NF_EXEC_DRY_RUN")
        .map(|v| v != "0" && !v.is_empty())
        .unwrap_or(false)
}

fn arg_str<'a>(a: &'a Args, k: &str) -> Option<&'a str> {
    a.get(k)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}
fn arg_i64(a: &Args, k: &str) -> Option<i64> {
    a.get(k).and_then(|v| v.as_i64())
}
fn arg_f64(a: &Args, k: &str) -> Option<f64> {
    a.get(k).and_then(|v| v.as_f64())
}

#[derive(Default)]
struct State {
    refs: Vec<RefEntry>,
    display: Option<(std::time::Instant, Display)>,
    packages: Option<(std::time::Instant, Vec<String>)>,
    /// Last point of a path drag in flight; a timeout cancels the touch there.
    touch_at: Option<(i64, i64)>,
    /// Epoch and observations of the state-bound actions (spec 0.5.0).
    book: Book,
    /// How long `app_open` waits for the launched app to own the focused window.
    verify_budget: Duration,
}

pub struct Executor {
    adb: Arc<dyn Adb>,
    state: Mutex<State>,
}

impl Executor {
    pub fn new(adb: Arc<dyn Adb>) -> Self {
        let st = State {
            verify_budget: Duration::from_millis(
                std::env::var("NF_OPEN_VERIFY_MS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1500),
            ),
            ..State::default()
        };
        Executor {
            adb,
            state: Mutex::new(st),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A call ran out of time: never leave a finger pressed on the glass.
    pub fn on_timeout(&self) {
        let at = self.st().touch_at.take();
        if let Some(p) = at {
            let _ = self.adb.shell(&input::cancel_touch(p));
        }
    }

    pub fn dispatch(&self, name: &str, a: &Args) -> ToolResult {
        match name {
            "ui_tree" => self.ui_tree(a),
            "ui_click" => self.guarded(name, a, |s| s.ui_click(a)),
            "ui_type" => self.guarded(name, a, |s| s.ui_type(a)),
            "ui_key" => self.guarded(name, a, |s| s.ui_key(a)),
            "ui_scroll" => self.guarded(name, a, |s| s.ui_scroll(a)),
            "ui_drag" => self.guarded(name, a, |s| s.ui_drag(a)),
            "ui_swipe" => self.guarded(name, a, |s| s.ui_swipe(a)),
            "screen_capture" => self.screen_capture(a),
            "device_nav" => self.guarded(name, a, |s| s.device_nav(a)),
            "device_info" => self.device_info(),
            "app_open" | "app_focus" => self.guarded(name, a, |s| s.app_open(a, name)),
            "app_quit" => self.guarded(name, a, |s| s.app_quit(a)),
            "app_list_running" => self.app_list_running(),
            "app_list_installed" => self.app_list_installed(a),
            // volume and media keys land on no screen: no freshness check, no epoch change
            "audio_change_volume" => self.audio_change_volume(a),
            "media_play_pause" => {
                self.key_press(keys::KEYCODE_MEDIA_PLAY_PAUSE, "Toggled play and pause.")
            }
            "media_next" => self.key_press(keys::KEYCODE_MEDIA_NEXT, "Skipped to the next track."),
            "media_previous" => {
                self.key_press(keys::KEYCODE_MEDIA_PREVIOUS, "Went to the previous track.")
            }
            other => Err(ToolError::unsupported(format!(
                "{other} is not available on Android"
            ))),
        }
    }

    // ---- display -------------------------------------------------------------------------

    /// Size, density and rotation. Re-read when the last read is older than `DISPLAY_TTL`: a
    /// swipe, a tap by coordinates and a tree read each need it, and the read is a 0.15 to
    /// 0.27 s round trip. A phone turned within that window gets one swipe in the old geometry.
    pub fn display(&self) -> Result<Display, ToolError> {
        self.display_within(DISPLAY_TTL)
    }

    /// The display read at most `ttl` ago, else a fresh read.
    fn display_within(&self, ttl: Duration) -> Result<Display, ToolError> {
        if let Some((at, d)) = self.st().display {
            if at.elapsed() <= ttl {
                return Ok(d);
            }
        }
        self.read_display()
    }

    /// One shell call: size, density and rotation.
    fn read_display(&self) -> Result<Display, ToolError> {
        let text = self
            .adb
            .shell(
                "wm size; wm density; dumpsys input | grep -m1 -E 'SurfaceOrientation|^ *Orientation:'; true",
            )?;
        let d = device::parse_display(&text).ok_or_else(|| {
            ToolError::failed(format!("cannot read the screen size from: {}", text.trim()))
        })?;
        self.st().display = Some((std::time::Instant::now(), d));
        Ok(d)
    }

    fn point(
        &self,
        a: &Args,
        ref_key: &str,
        x_key: &str,
        y_key: &str,
    ) -> Result<Option<(i64, i64)>, ToolError> {
        if let Some(r) = arg_str(a, ref_key) {
            let st = self.st();
            if st.refs.is_empty() {
                return Err(ToolError::not_found(format!(
                    "unknown ref '{r}'; call ui_tree first (refs are replaced on every ui_tree)"
                )));
            }
            let e = st.refs.iter().find(|e| e.rf == r).ok_or_else(|| {
                ToolError::not_found(format!("unknown ref '{r}'; call ui_tree again"))
            })?;
            return Ok(Some(e.bounds.center()));
        }
        match (arg_f64(a, x_key), arg_f64(a, y_key)) {
            (Some(x), Some(y)) => {
                let d = self.display()?;
                if !d.contains(x, y) {
                    return Err(ToolError::failed(format!(
                        "point ({x}, {y}) is outside the {}x{} screen",
                        d.w, d.h
                    )));
                }
                Ok(Some((x.round() as i64, y.round() as i64)))
            }
            (None, None) => Ok(None),
            _ => Err(ToolError::failed(format!("give both {x_key} and {y_key}"))),
        }
    }

    // ---- reading -------------------------------------------------------------------------

    fn dump(&self) -> Result<uitree::Hierarchy, ToolError> {
        // Dump to a file first: Android 14 (Samsung One UI 6) accepts `dump /dev/tty` but
        // prints only the "dumped to" line, which cost 2.8 s for nothing on every call.
        // uiautomator exits non-zero when the screen never settles; keep its stdout as the reason.
        let file = self
            .adb
            .shell("uiautomator dump /data/local/tmp/nf_ui.xml; cat /data/local/tmp/nf_ui.xml");
        let text = match file {
            Ok(f) if f.contains("<hierarchy") => f,
            first => {
                let primary = self
                    .adb
                    .shell("uiautomator dump /dev/tty")
                    .unwrap_or_default();
                if primary.contains("<hierarchy") {
                    primary
                } else {
                    let first = match first {
                        Ok(f) => f,
                        Err(e) => e.message.clone(),
                    };
                    let why = first
                        .lines()
                        .chain(primary.lines())
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("no output")
                        .to_string();
                    let hint = if why.contains("idle state") {
                        " (the screen keeps animating; uiautomator waits for it to settle. The phone app reads the tree without waiting)"
                    } else {
                        ""
                    };
                    return Err(ToolError::failed(format!(
                        "uiautomator gave no tree: {}{hint}",
                        why.trim()
                    )));
                }
            }
        };
        uitree::parse_hierarchy(&text)
            .map_err(|e| ToolError::failed(format!("cannot read the UI dump: {e}")))
    }

    fn ui_tree(&self, a: &Args) -> ToolResult {
        let max_depth = arg_i64(a, "max_depth").unwrap_or(12).clamp(1, 40) as usize;
        let max_nodes = arg_i64(a, "max_nodes").unwrap_or(400).clamp(1, 3000) as usize;
        // The probe comes first: if the screen changes while the slow dump runs, the action-time
        // probe differs from this fingerprint and the call is refused, never the other way round.
        let probe = self.probe()?;
        let h = self.dump()?;
        // The dump carries its own rotation, so a display read up to a minute old is enough
        // for the size: no second round trip after the 3 s dump.
        let mut d = self.display_within(Duration::from_secs(60)).ok();
        if let (Some(disp), Some(rot)) = (d.as_mut(), h.rotation) {
            // the dump knows the rotation it was taken in: trust it over the separate query
            if (rot % 2) != (disp.rotation % 2) {
                std::mem::swap(&mut disp.w, &mut disp.h);
            }
            disp.rotation = rot;
        }
        let screen = d.map(|d| (d.w, d.h)).unwrap_or((0, 0));
        let r = uitree::render(
            &h,
            &RenderOpts {
                max_depth,
                max_nodes,
                screen,
            },
        );
        let ids: Map<String, Value> = r
            .refs
            .iter()
            .filter(|e| !e.resource_id.is_empty())
            .map(|e| (e.rf.clone(), json!(uitree::short_id(&e.resource_id))))
            .collect();
        let package = r.package.clone();
        let full: Map<String, Value> = r
            .full
            .iter()
            .map(|(rf, t)| (rf.clone(), json!(t)))
            .collect();
        let out = Out::new(format!(
            "{} elements in {}.",
            r.count,
            if package.is_empty() { "the screen" } else { &package }
        ))
        .with("app", apps::display_name(&package))
        .with("package", package)
        .with("window", "")
        .with("nodes", r.count)
        .with("truncated", r.truncated)
        .with("tree", r.text.clone())
.with("ids", Value::Object(ids))
        .with("full", Value::Object(full))
        .with("screen", json!({"width": screen.0, "height": screen.1, "rotation": d.map(|d| d.rotation).unwrap_or(0)}));
        let state_id = {
            let mut st = self.st();
            st.refs = r.refs;
            let id = st.book.observe("tree", &probe, None);
            st.book.bind_refs(&id);
            id
        };
        Ok(out.with("state_id", state_id))
    }

    fn screen_capture(&self, a: &Args) -> ToolResult {
        let max_side = arg_i64(a, "max_side").unwrap_or(1280).clamp(64, 4096) as u32;
        let probe = self.probe()?;
        let raw = self
            .adb
            .exec_out("screencap")
            .ok()
            .and_then(|b| image::decode_raw(&b).ok());
        let img = match raw {
            Some(img) => img,
            None => {
                let bytes = self.adb.exec_out("screencap -p")?;
                image::decode_png(&bytes)
                    .map_err(|e| ToolError::failed(format!("screencap: {e}")))?
            }
        };
        let (fw, fh) = (img.width, img.height);
        let blank = img.looks_blank();
        let img = img.fit(max_side);
        let png = img.to_png().map_err(ToolError::failed)?;
        let spp = fw as f64 / img.width as f64;
        let mut out = Out::new(format!(
            "Captured the screen at {}x{}.",
            img.width, img.height
        ))
        .with("width", img.width)
        .with("height", img.height)
        .with("origin_x", 0)
        .with("origin_y", 0)
        .with("screen_per_pixel", (spp * 1000.0).round() / 1000.0)
        .with(
            "scale",
            ((img.width as f64 / fw as f64) * 1000.0).round() / 1000.0,
        )
        .with("screen_width", fw)
        .with("screen_height", fh)
        .with("target", "screen");
        if blank {
            out = out.with("blank", true).with(
                "note",
                "the frame is all black: the app marks its screen secure (FLAG_SECURE) or the screen is off",
            );
        }
        let state_id = self.st().book.observe("screen", &probe, None);
        Ok(out.with("state_id", state_id).image(png))
    }

    // ---- state-bound actions (spec 0.5.0) ---------------------------------------------------

    /// One cheap shell round trip: screen on, keyguard, front window, geometry. Also refreshes
    /// the display cache, so a swipe or a tap by point right after needs no second read.
    fn probe(&self) -> Result<Probe, ToolError> {
        let text = self.adb.shell(state::PROBE_SCRIPT)?;
        let p = state::parse_probe(&text);
        if let Some(d) = p.display {
            self.st().display = Some((std::time::Instant::now(), d));
        }
        Ok(p)
    }

    pub fn set_require_state(&self, on: bool) {
        self.st().book.require_state = on;
    }

    pub fn set_state_ttl(&self, ttl: Duration) {
        self.st().book.set_ttl(ttl);
    }

    fn stale(&self, why: Stale) -> ToolError {
        let e = self.st().book.epoch();
        // a screen that is off or locked is not fixed by looking again: say only what to do
        let hint = if matches!(why.reason, "screen_off" | "keyguard") {
            String::new()
        } else {
            " The action was refused because the screen is not the one it was planned on; observe again.".to_string()
        };
        ToolError::failed(format!(
            "Not run: {}. (stale_state: {}){hint}",
            why.message, why.reason
        ))
        .with(
            "outcome",
            Outcome {
                status: "stale_state",
                admitted: false,
                grounded: None,
                dispatched: Some(false),
                state_id: None,
                epoch_before: e,
                epoch_after: e,
                reason: Some(why.reason),
            }
            .to_value(),
        )
    }

    /// A call that may have started when the executor gave up on it: input may have reached the
    /// phone, so the epoch advances and the result says `uncertain`.
    pub fn timeout_outcome(&self, name: &str) -> Option<Value> {
        let exempt = is_read_only(name)
            || matches!(
                name,
                "audio_change_volume" | "media_play_pause" | "media_next" | "media_previous"
            );
        if exempt {
            return None;
        }
        let (before, after) = self.st().book.advance();
        Some(
            Outcome {
                status: "uncertain",
                admitted: true,
                grounded: None,
                dispatched: None,
                state_id: None,
                epoch_before: before,
                epoch_after: after,
                reason: None,
            }
            .to_value(),
        )
    }

    /// Run a mutating tool behind the freshness check and report the separate facts of the
    /// outcome: admitted, grounded, dispatched (never verified: the agent looks again).
    fn guarded(&self, name: &str, a: &Args, f: impl FnOnce(&Self) -> ToolResult) -> ToolResult {
        let has = |k: &str| a.contains_key(k);
        let (place, uses_ref) = match name {
            "ui_click" => (true, has("ref")),
            "ui_drag" => (true, has("from_ref") || has("to_ref")),
            "ui_scroll" | "ui_swipe" => (has("ref") || has("x") || has("y"), has("ref")),
            "ui_type" => (has("ref"), has("ref")),
            _ => (false, false),
        };
        let probe = self.probe()?;
        state::screen_ready(&probe).map_err(|w| self.stale(w))?;
        let (bound, before) = {
            let st = self.st();
            let r = st.book.check(
                arg_str(a, "state_id"),
                uses_ref,
                place,
                a.get("continues")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                &probe,
            );
            (r, st.book.epoch())
        };
        let bound = bound.map_err(|w| self.stale(w))?;
        let res = f(self);
        let after = self.st().book.epoch();
        let dispatched = after > before;
        let outcome = |status, grounded, dispatched| {
            Outcome {
                status,
                admitted: true,
                grounded,
                dispatched,
                state_id: bound.clone(),
                epoch_before: before,
                epoch_after: after,
                reason: None,
            }
            .to_value()
        };
        match res {
            Ok(out) => {
                let status = if dispatched {
                    "dispatched"
                } else {
                    "not_dispatched"
                };
                let g = place.then_some(true);
                Ok(out.with("outcome", outcome(status, g, Some(dispatched))))
            }
            Err(e) if dispatched => {
                // input was sent (or may have been) and the call did not end cleanly
                let g = place.then_some(true);
                Err(e.with("outcome", outcome("uncertain", g, None)))
            }
            Err(e) => {
                let g = place.then_some(false);
                Err(e.with("outcome", outcome("refused", g, Some(false))))
            }
        }
    }

    // ---- touching ------------------------------------------------------------------------

    /// Send input to the phone. The epoch advances first: from here on input may have been
    /// dispatched, so no earlier observation can be reused, whatever the shell answers.
    fn run(&self, script: &str) -> Result<(), ToolError> {
        self.st().book.advance();
        self.adb.shell(script).map(|_| ())
    }

    /// A key that lands on no screen (volume, media): the epoch stays.
    fn run_quiet(&self, script: &str) -> Result<(), ToolError> {
        self.adb.shell(script).map(|_| ())
    }

    fn ui_click(&self, a: &Args) -> ToolResult {
        if arg_str(a, "button").is_some_and(|b| b != "left") {
            return Err(ToolError::unsupported(
                "a touch screen has only one button: use left",
            ));
        }
        if a.get("modifiers")
            .and_then(|m| m.as_array())
            .is_some_and(|m| !m.is_empty())
        {
            return Err(ToolError::unsupported(
                "modifier keys are not held during a tap on Android",
            ));
        }
        let (x, y) = self
            .point(a, "ref", "x", "y")?
            .ok_or_else(|| ToolError::failed("ui_click needs a ref or x and y"))?;
        let count = arg_i64(a, "count").unwrap_or(1).clamp(1, 3);
        let hold = arg_i64(a, "hold_ms").unwrap_or(0);
        if hold > 0 {
            if count != 1 {
                return Err(ToolError::failed("hold_ms needs count 1"));
            }
            self.run(&input::long_press(x, y, hold))?;
            return Ok(Out::new(format!("Long pressed ({x}, {y}) for {hold} ms."))
                .with("x", x)
                .with("y", y));
        }
        self.run(&input::tap(x, y, count))?;
        let what = match count {
            1 => "Tapped",
            2 => "Double tapped",
            _ => "Triple tapped",
        };
        Ok(Out::new(format!("{what} ({x}, {y})."))
            .with("x", x)
            .with("y", y))
    }

    fn ui_swipe(&self, a: &Args) -> ToolResult {
        let dir =
            arg_str(a, "direction").ok_or_else(|| ToolError::failed("direction is required"))?;
        let d = self.display()?;
        let at = self
            .point(a, "ref", "x", "y")?
            .map(|(x, y)| (x as f64, y as f64));
        let dist = arg_f64(a, "distance").unwrap_or(0.5);
        let dur = arg_i64(a, "duration_ms").unwrap_or(250);
        let (x1, y1, x2, y2) = input::swipe_vector(&d, dir, dist, at)?;
        self.run(&input::swipe(x1, y1, x2, y2, dur))?;
        Ok(Out::new(format!("Swiped {dir}."))
            .with("from", json!([x1, y1]))
            .with("to", json!([x2, y2])))
    }

    fn ui_scroll(&self, a: &Args) -> ToolResult {
        let dx = arg_i64(a, "dx").unwrap_or(0);
        let dy = arg_i64(a, "dy").unwrap_or(0);
        let d = self.display()?;
        let at = self
            .point(a, "ref", "x", "y")?
            .map(|(x, y)| (x as f64, y as f64));
        // A small number is a count of swipes ("three times"), not three pixels or three rows:
        // dy 3 scrolls three screens' worth, one swipe each (at most ten).
        let (times, dx, dy) = match (dx, dy) {
            (0, n) if (1..50).contains(&n.abs()) => (n.abs().min(10), 0, n.signum() * 800),
            (n, 0) if (1..50).contains(&n.abs()) => (n.abs().min(10), n.signum() * 800, 0),
            _ => (1, dx, dy),
        };
        let (mut x1, mut y1, mut x2, mut y2) = (0, 0, 0, 0);
        for _ in 0..times {
            (x1, y1, x2, y2) = input::scroll_vector(&d, dx, dy, at)?;
            // a slower swipe scrolls and stops; a fast one flings
            self.run(&input::swipe(x1, y1, x2, y2, 450))?;
        }
        let dir = if dy.abs() >= dx.abs() {
            if dy > 0 {
                "down"
            } else {
                "up"
            }
        } else if dx > 0 {
            "right"
        } else {
            "left"
        };
        Ok(Out::new(format!("Scrolled {dir}."))
            .with("from", json!([x1, y1]))
            .with("to", json!([x2, y2])))
    }

    fn ui_drag(&self, a: &Args) -> ToolResult {
        if arg_str(a, "button").is_some_and(|b| b != "left") {
            return Err(ToolError::unsupported(
                "a touch screen has only one button: use left",
            ));
        }
        if a.get("modifiers")
            .and_then(|m| m.as_array())
            .is_some_and(|m| !m.is_empty())
        {
            return Err(ToolError::unsupported(
                "modifier keys are not held during a drag on Android",
            ));
        }
        let from = self
            .point(a, "from_ref", "from_x", "from_y")?
            .ok_or_else(|| ToolError::failed("ui_drag needs from_ref or from_x and from_y"))?;
        let to = self
            .point(a, "to_ref", "to_x", "to_y")?
            .ok_or_else(|| ToolError::failed("ui_drag needs to_ref or to_x and to_y"))?;
        let dur = arg_i64(a, "duration_ms").unwrap_or(400);
        let hold = arg_i64(a, "hold_ms").unwrap_or(0);
        let mut pts = vec![from];
        if let Some(path) = a.get("path").and_then(|p| p.as_array()) {
            for p in path {
                if let (Some(x), Some(y)) = (p["x"].as_f64(), p["y"].as_f64()) {
                    pts.push((x.round() as i64, y.round() as i64));
                }
            }
        }
        pts.push(to);
        if pts.len() == 2 && hold == 0 {
            self.run(&input::swipe(from.0, from.1, to.0, to.1, dur))?;
            return Ok(Out::new(format!(
                "Dragged from ({}, {}) to ({}, {}).",
                from.0, from.1, to.0, to.1
            )));
        }
        let (script, last) = input::path_drag(&pts, hold, dur);
        self.st().touch_at = Some(last);
        let r = self.run(&script);
        self.st().touch_at = None;
        r?;
        Ok(Out::new(format!("Dragged through {} points.", pts.len())).with("points", pts.len()))
    }

    // ---- keys and text -------------------------------------------------------------------

    fn focused_is_password(&self) -> Result<bool, ToolError> {
        Ok(uitree::focused_password(&self.dump()?))
    }

    fn ui_type(&self, a: &Args) -> ToolResult {
        let text = a
            .get("text")
            .and_then(|t| t.as_str())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| ToolError::failed("text must not be empty"))?;
        let cmds = input::type_commands(text)?;
        if let Some(r) = arg_str(a, "ref") {
            let (x, y) = self
                .point(a, "ref", "x", "y")?
                .ok_or_else(|| ToolError::not_found(format!("unknown ref '{r}'")))?;
            let secure_ref = self
                .st()
                .refs
                .iter()
                .any(|e| e.rf == r && (e.password || e.role == "SecureTextField"));
            if secure_ref && !secure::allowed(a) {
                return Err(secure::refusal());
            }
            self.run(&input::tap(x, y, 1))?;
        } else if !secure::allowed(a) && self.focused_is_password()? {
            return Err(secure::refusal());
        }
        self.run(&cmds.join("; "))?;
        // the text is never echoed: only its length
        Ok(
            Out::new(format!("Typed {} characters.", text.chars().count()))
                .with("characters", text.chars().count()),
        )
    }

    fn ui_key(&self, a: &Args) -> ToolResult {
        let chord =
            arg_str(a, "chord").ok_or_else(|| ToolError::failed("chord must not be empty"))?;
        let c = keys::parse_chord(chord)?;
        if c.types_character && !secure::allowed(a) && self.focused_is_password()? {
            return Err(secure::refusal());
        }
        let cmd = keys::chord_command(&c, arg_i64(a, "hold_ms"))?;
        self.run(&cmd)?;
        Ok(Out::new(format!("Pressed {chord}.")))
    }

    fn key_press(&self, code: u32, summary: &str) -> ToolResult {
        self.run_quiet(&format!("input keyevent {code}"))?;
        Ok(Out::new(summary))
    }

    fn device_nav(&self, a: &Args) -> ToolResult {
        let target = arg_str(a, "target").ok_or_else(|| ToolError::failed("target is required"))?;
        let (cmd, said) = match target {
            "back" => (
                format!("input keyevent {}", keys::KEYCODE_BACK),
                "Went back.",
            ),
            "home" => (
                format!("input keyevent {}", keys::KEYCODE_HOME),
                "Went to the home screen.",
            ),
            "recents" => (
                format!("input keyevent {}", keys::KEYCODE_APP_SWITCH),
                "Opened recent apps.",
            ),
            "notifications" => (
                "cmd statusbar expand-notifications".to_string(),
                "Pulled down the notifications.",
            ),
            "quick_settings" => (
                "cmd statusbar expand-settings".to_string(),
                "Opened the quick settings.",
            ),
            "close_shade" => ("cmd statusbar collapse".to_string(), "Closed the shade."),
            other => return Err(ToolError::failed(format!("unknown target '{other}'"))),
        };
        self.run(&cmd)?;
        Ok(Out::new(said).with("target", target))
    }

    fn audio_change_volume(&self, a: &Args) -> ToolResult {
        let delta = arg_i64(a, "delta").ok_or_else(|| ToolError::failed("delta is required"))?;
        if delta == 0 {
            return Ok(Out::new("Volume unchanged."));
        }
        // about 15 steps on the media stream: one key press is roughly 7 percent
        let steps = ((delta.abs() as f64) / 7.0).round().max(1.0) as usize;
        let code = if delta > 0 {
            keys::KEYCODE_VOLUME_UP
        } else {
            keys::KEYCODE_VOLUME_DOWN
        };
        let codes = vec![code.to_string(); steps.min(20)].join(" ");
        self.run_quiet(&format!("input keyevent {codes}"))?;
        Ok(Out::new(format!(
            "Pressed volume {} {} times.",
            if delta > 0 { "up" } else { "down" },
            steps.min(20)
        ))
        .with("steps", steps.min(20)))
    }

    // ---- apps ----------------------------------------------------------------------------

    fn installed(&self) -> Result<Vec<String>, ToolError> {
        if let Some((at, v)) = &self.st().packages {
            if at.elapsed() < Duration::from_secs(60) {
                return Ok(v.clone());
            }
        }
        let v = apps::parse_packages(&self.adb.shell("pm list packages")?);
        self.st().packages = Some((std::time::Instant::now(), v.clone()));
        Ok(v)
    }

    fn resolve_app(&self, spoken: &str) -> Result<String, ToolError> {
        match apps::resolve(spoken, &self.installed()?) {
            Resolved::One(p) => Ok(p),
            Resolved::Ambiguous(c) => Err(ToolError::ambiguous(format!(
                "'{spoken}' matches several apps"
            ))
            .with("candidates", json!(c))),
            Resolved::None => Err(ToolError::not_found(format!(
                "no installed app matches '{spoken}'"
            ))),
        }
    }

    fn app_open(&self, a: &Args, tool: &str) -> ToolResult {
        let spoken = arg_str(a, "app").ok_or_else(|| ToolError::failed("app must not be empty"))?;
        let pkg = self.resolve_app(spoken)?;
        self.st().book.advance();
        let resolved = self.adb.shell(&format!(
            "cmd package resolve-activity --brief -c android.intent.category.LAUNCHER {}",
            sh_quote(&pkg)
        ))?;
        // The component goes through the device shell: `Shell$HomeActivity` must reach `am` with
        // its dollar sign, and `am` writes its errors on stderr (`2>&1` brings them here).
        let mut via = None;
        if let Some(comp) = apps::parse_component(&resolved) {
            let out = self
                .adb
                .shell(&format!("am start -n {} 2>&1", sh_quote(&comp)))?;
            if !apps::launch_failed(&out) && self.wait_front(&pkg) {
                via = Some("component");
            }
        }
        if via.is_none() {
            let out = self.adb.shell(&format!(
                "monkey -p {} -c android.intent.category.LAUNCHER 1 2>&1",
                sh_quote(&pkg)
            ))?;
            if out.contains("No activities found") || apps::launch_failed(&out) {
                return Err(ToolError::failed(format!(
                    "{pkg} has no launchable activity"
                )));
            }
            if self.wait_front(&pkg) {
                via = Some("monkey");
            }
        }
        let name = apps::display_name(&pkg);
        let Some(via) = via else {
            let now = self
                .front_package()
                .map(|p| format!(" {} is in front.", apps::display_name(&p)))
                .unwrap_or_default();
            return Err(ToolError::failed(format!(
                "I tried to open {name} but it did not come to the front.{now}"
            ))
            .with("package", pkg));
        };
        let verb = if tool == "app_focus" {
            "Brought"
        } else {
            "Opened"
        };
        Ok(Out::new(if tool == "app_focus" {
            format!("{verb} {name} to the front.")
        } else {
            format!("{verb} {name}.")
        })
        .with("app", name)
        .with("package", pkg)
        .with("launched_via", via))
    }

    /// The package that owns the focused window, from one cheap `dumpsys` read.
    fn front_package(&self) -> Option<String> {
        let text = self
            .adb
            .shell("dumpsys window | grep -m1 mCurrentFocus")
            .ok()?;
        device::parse_focus(&text).map(|(p, _)| p)
    }

    /// Poll until `pkg` owns the focused window, for at most the verify budget.
    fn wait_front(&self, pkg: &str) -> bool {
        let budget = self.st().verify_budget;
        let start = std::time::Instant::now();
        loop {
            if self.front_package().as_deref() == Some(pkg) {
                return true;
            }
            if start.elapsed() >= budget {
                return false;
            }
            std::thread::sleep(Duration::from_millis(120).min(budget));
        }
    }

    /// How long `app_open` waits for the app to be in front after a launch (default 1.5 s).
    pub fn set_verify_budget(&self, d: Duration) {
        self.st().verify_budget = d;
    }

    fn app_quit(&self, a: &Args) -> ToolResult {
        let spoken = arg_str(a, "app").ok_or_else(|| ToolError::failed("app must not be empty"))?;
        let pkg = self.resolve_app(spoken)?;
        self.run(&format!("am force-stop {}", sh_quote(&pkg)))?;
        let name = apps::display_name(&pkg);
        // Android has no polite quit: the process is stopped
        Ok(Out::new(format!("Stopped {name}."))
            .with("exited", true)
            .with("forced", true)
            .with("package", pkg))
    }

    fn app_list_running(&self) -> ToolResult {
        let text = self.adb.shell(
            "dumpsys window | grep -m1 mCurrentFocus; dumpsys activity recents | grep cmp=",
        )?;
        let focus = device::parse_focus(&text);
        let activity = focus.as_ref().map(|(_, a)| a.clone());
        let front = focus.map(|(p, _)| p);
        let mut pkgs = apps::parse_recent_packages(&text);
        if let Some(f) = &front {
            pkgs.retain(|p| p != f);
            pkgs.insert(0, f.clone());
        }
        let list: Vec<Value> = pkgs
            .iter()
            .map(|p| json!({"name": apps::display_name(p), "package": p, "frontmost": front.as_deref() == Some(p.as_str())}))
            .collect();
        Ok(Out::new(format!("{} apps running or recent.", list.len()))
            .with("apps", list)
            .with("frontmost", front.as_ref().map(|p| apps::display_name(p)))
            .with("package", front)
            .with("activity", activity))
    }

    fn app_list_installed(&self, a: &Args) -> ToolResult {
        let limit = arg_i64(a, "limit").unwrap_or(50).clamp(1, 200) as usize;
        let query = arg_str(a, "query").map(apps::norm).unwrap_or_default();
        let all = self.installed()?;
        let third: Vec<String> = apps::parse_packages(&self.adb.shell("pm list packages -3")?);
        let mut list: Vec<Value> = all
            .iter()
            .filter(|p| {
                let name = apps::display_name(p);
                let known = !name.eq_ignore_ascii_case(p.rsplit('.').next().unwrap_or(""));
                if query.is_empty() {
                    third.contains(p) || known
                } else {
                    p.to_ascii_lowercase().contains(&query.replace(' ', "")) || name.to_ascii_lowercase().contains(&query)
                }
            })
            .map(|p| json!({"name": apps::display_name(p), "package": p, "user_installed": third.contains(p)}))
            .collect();
        let total = list.len();
        list.truncate(limit);
        Ok(Out::new(format!("{total} apps."))
            .with("apps", list)
            .with("total", total))
    }

    // ---- the device itself ---------------------------------------------------------------

    fn device_info(&self) -> ToolResult {
        let script = "echo model=$(getprop ro.product.model); echo manufacturer=$(getprop ro.product.manufacturer); \
echo release=$(getprop ro.build.version.release); echo sdk=$(getprop ro.build.version.sdk); \
echo patch=$(getprop ro.build.version.security_patch); echo locale=$(getprop persist.sys.locale); \
echo locale_default=$(getprop ro.product.locale); echo device=$(getprop ro.product.device); \
wm size; wm density; dumpsys input | grep -m1 -E 'SurfaceOrientation|^ *Orientation:'; dumpsys battery | grep level; \
dumpsys power | grep -m1 mWakefulness=; dumpsys window | grep -m1 mCurrentFocus";
        let text = self.adb.shell(script)?;
        let m = device::kv(&text);
        let disp = device::parse_display(&text);
        if m.get("model").map(|v| v.is_empty()).unwrap_or(true) && disp.is_none() {
            return Err(ToolError::failed(
                "the device did not answer device_info; is the screen on and ADB authorised?",
            ));
        }
        let get = |k: &str| m.get(k).cloned().unwrap_or_default();
        let sdk = get("sdk").parse::<i64>().ok();
        let awake = m.get("mWakefulness").map(|w| w == "Awake");
        let locale = if get("locale").is_empty() {
            get("locale_default")
        } else {
            get("locale")
        };
        let front = device::parse_focus(&text);
        let serial = self.adb.serial();
        let wireless = serial.as_deref().is_some_and(|s| s.contains(':'));
        let model = get("model");
        let manufacturer = get("manufacturer");
        Ok(Out::new(format!(
            "{} {} on Android {}.",
            manufacturer,
            if model.is_empty() { "phone".to_string() } else { model.clone() },
            get("release")
        ))
        .with("platform", "android")
        .with("model", model)
        .with("manufacturer", manufacturer)
        .with("device", get("device"))
        .with("os_version", get("release"))
        .with("sdk", sdk)
        .with("security_patch", get("patch"))
        .with("locale", locale)
        .with(
            "screen",
            disp.map(|d| json!({"width": d.w, "height": d.h, "density_dpi": d.dpi, "rotation": d.rotation, "dp_width": (d.w * 160) / d.dpi.max(1)})),
        )
        .with("battery_percent", device::parse_battery(&text))
        .with("awake", awake)
        .with("foreground_package", front.as_ref().map(|f| f.0.clone()))
        .with("foreground_app", front.as_ref().map(|f| apps::display_name(&f.0)))
        .with("connection", if wireless { "wifi" } else { "usb" })
        .with("control", "adb")
        .with("serial_known", serial.is_some()))
    }
}

impl Executor {
    /// Run one tool call from MCP: dry-run handling lives in the server, this is the live path.
    pub fn call(&self, name: &str, args: &Args) -> ToolResult {
        self.dispatch(name, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::MockAdb;

    #[test]
    fn a_timeout_cancels_a_touch_in_flight() {
        let adb = Arc::new(MockAdb::new());
        let ex = Executor::new(adb.clone());
        ex.on_timeout();
        assert!(adb.commands().is_empty(), "nothing to cancel");
        ex.st().touch_at = Some((9, 9));
        ex.on_timeout();
        assert_eq!(adb.commands(), ["input motionevent CANCEL 9 9"]);
        ex.on_timeout();
        assert_eq!(adb.commands().len(), 1, "cancelled once");
    }

    #[test]
    fn read_only_classification_and_budgets() {
        for n in [
            "ui_tree",
            "screen_capture",
            "device_info",
            "app_list_running",
            "app_list_installed",
        ] {
            assert!(is_read_only(n), "{n}");
        }
        for n in ["ui_click", "ui_swipe", "device_nav", "app_quit", "ui_type"] {
            assert!(!is_read_only(n), "{n}");
        }
        assert!(timeout_for("ui_drag") > Duration::from_secs(20));
    }

    #[test]
    fn unlisted_tools_are_unsupported() {
        let ex = Executor::new(Arc::new(MockAdb::new()));
        let e = ex.dispatch("ui_move", &Args::new()).unwrap_err();
        assert_eq!(e.code, "unsupported");
    }
}
