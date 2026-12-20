use serde_json::Value;

/// What kind of change the executor saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A new window appeared.
    WindowOpened,
    /// A window went away.
    WindowClosed,
    /// A dialog, system dialog or sheet appeared.
    Dialog,
    /// A notification banner appeared.
    Banner,
    /// The focused window changed.
    FocusChanged,
    /// Another app came to the front.
    AppActivated,
    /// A window title changed.
    TitleChanged,
    /// A large, settled visual change.
    VisualChange,
    /// Anything else the executor reports.
    Other,
}

impl Kind {
    fn parse(s: &str) -> Kind {
        match s {
            "window_opened" => Kind::WindowOpened,
            "window_closed" => Kind::WindowClosed,
            "dialog" => Kind::Dialog,
            "banner" => Kind::Banner,
            "focus_changed" => Kind::FocusChanged,
            "app_activated" => Kind::AppActivated,
            "title_changed" => Kind::TitleChanged,
            "visual_change" => Kind::VisualChange,
            _ => Kind::Other,
        }
    }
}

/// One compact change event from the executor's perception stream.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeEvent {
    /// Sequence number, increasing.
    pub seq: u64,
    /// Milliseconds on the executor's monotonic clock.
    pub t_ms: u64,
    /// Kind.
    pub kind: Kind,
    /// App the change belongs to (may be empty).
    pub app: String,
    /// Window title (data from the screen; never logged).
    pub title: String,
    /// Bounding box `[x, y, w, h]` in screen points, when known.
    pub bbox: Option<[f64; 4]>,
    /// Changed area as a fraction of the screen, 0 to 1.
    pub area: f64,
    /// How significant the executor judged it, 0 to 1.
    pub significance: f64,
    /// Free detail such as `still_changing`.
    pub detail: String,
}

impl ChangeEvent {
    /// Parse one event object; `None` without a `seq`.
    pub fn from_value(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let bbox = v.get("bbox").and_then(Value::as_array).and_then(|a| {
            (a.len() == 4).then(|| {
                let g = |i: usize| a[i].as_f64().unwrap_or(0.0);
                [g(0), g(1), g(2), g(3)]
            })
        });
        Some(Self {
            seq: v.get("seq").and_then(Value::as_u64)?,
            t_ms: v.get("t_ms").and_then(Value::as_u64).unwrap_or(0),
            kind: Kind::parse(&s("kind")),
            app: s("app"),
            title: s("title"),
            bbox,
            area: f("area"),
            significance: f("significance"),
            detail: s("detail"),
        })
    }
}

/// The executor's summary of the live screen at poll time.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PollState {
    /// Front app.
    pub front_app: String,
    /// Title of the focused window.
    pub window_title: String,
    /// Milliseconds since the last unmasked visual change.
    pub quiet_ms: u64,
    /// The executor's own verdict that the screen is quiet.
    pub settled: bool,
    /// Cells ignored because they change continuously (video, animation).
    pub masked_cells: u32,
    /// Whether the capture stream runs.
    pub streaming: bool,
}

/// The result of one `perception_poll` call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Poll {
    /// Newest sequence number the executor has.
    pub seq: u64,
    /// Events after the cursor, oldest first.
    pub events: Vec<ChangeEvent>,
    /// Live summary.
    pub state: PollState,
}

impl Poll {
    /// Parse the data object of a `perception_poll` result.
    pub fn from_value(v: &Value) -> Option<Self> {
        let seq = v.get("seq").and_then(Value::as_u64)?;
        let events = v
            .get("events")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(ChangeEvent::from_value).collect())
            .unwrap_or_default();
        let st = v.get("state").cloned().unwrap_or(Value::Null);
        let s = |k: &str| st.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Self {
            seq,
            events,
            state: PollState {
                front_app: s("front_app"),
                window_title: s("window_title"),
                quiet_ms: st.get("quiet_ms").and_then(Value::as_u64).unwrap_or(0),
                settled: st.get("settled").and_then(Value::as_bool).unwrap_or(false),
                masked_cells: st.get("masked_cells").and_then(Value::as_u64).unwrap_or(0) as u32,
                streaming: st
                    .get("streaming")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_poll_parses_events_and_state() {
        let p = Poll::from_value(&json!({
            "seq": 7,
            "events": [
                {"seq": 6, "t_ms": 100, "kind": "window_opened", "app": "Google Chrome",
                 "title": "Who's using Chrome?", "bbox": [10, 20, 300, 400], "area": 0.2, "significance": 0.8},
                {"seq": 7, "t_ms": 130, "kind": "mystery"},
                {"kind": "banner"}
            ],
            "state": {"front_app": "Google Chrome", "quiet_ms": 310, "settled": true, "streaming": true, "masked_cells": 4}
        }))
        .unwrap();
        assert_eq!(p.seq, 7);
        assert_eq!(p.events.len(), 2, "an event without seq is dropped");
        assert_eq!(p.events[0].kind, Kind::WindowOpened);
        assert_eq!(p.events[0].bbox, Some([10.0, 20.0, 300.0, 400.0]));
        assert_eq!(p.events[1].kind, Kind::Other);
        assert!(p.state.settled && p.state.streaming);
        assert_eq!(p.state.masked_cells, 4);
    }

    #[test]
    fn a_result_without_seq_is_not_a_poll() {
        assert!(Poll::from_value(&json!({"events": []})).is_none());
    }
}
