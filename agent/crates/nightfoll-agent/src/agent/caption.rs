//! The one-line caption under the agent cursor: what NightFoll is doing, or its short reply.
//!
//! Hard rule: a caption costs nothing. It is built from text the agent already has (the tool
//! name and arguments of the call it is about to send, the reply it already wrote), never by a
//! model, and it travels on messages that go out anyway: `params._meta` of the `tools/call`
//! (see `nf_mcp::McpClient::set_captioner`) or, for a reply with no action, one notification
//! line that nobody waits for.
//!
//! Privacy: a caption never carries typed text, the contents of the screen or a password. It
//! names apps, sites (the host only), settings and people the user spoke of.

use super::*;
use nf_mcp::Captioner;
use serde_json::Value;
use std::sync::Mutex;

/// How long the app named by an `app_open` is remembered for "Typing in Notes".
const APP_MEMORY: Duration = Duration::from_secs(20);
/// How long a hint for the next acting call stays valid.
const HINT_TTL: Duration = Duration::from_secs(8);
/// Longest reply or question: it is read, so it is shown whole.
const REPLY_MAX: usize = 150;
/// The ellipsis used when a caption is cut.
const ELLIPSIS: char = '\u{2026}';

/// Turns calls and replies into captions of at most `max` characters.
pub(crate) struct Captions {
    max: usize,
    last_app: Mutex<Option<(String, Instant)>>,
    hint: Mutex<Option<(String, Instant)>>,
}

impl Captions {
    pub(crate) fn new(max: usize) -> Self {
        Self {
            max: max.max(12),
            last_app: Mutex::new(None),
            hint: Mutex::new(None),
        }
    }

    /// The function the MCP client calls for every tool call.
    pub(crate) fn captioner(self: &Arc<Self>) -> Captioner {
        let me = self.clone();
        Arc::new(move |name, args| me.for_call(name, args))
    }

    /// The caption of a call about to be sent, `None` for a read or an unknown tool.
    pub(crate) fn for_call(&self, name: &str, args: &Value) -> Option<String> {
        if let Some(a) = app_of(name, args) {
            *self.last_app.lock().unwrap_or_else(|e| e.into_inner()) = Some((a, Instant::now()));
        }
        let base = self.base_caption(name, args)?;
        let hinted = self
            .hint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|(_, t)| t.elapsed() <= HINT_TTL);
        Some(self.fit(&hinted.map(|(h, _)| h).unwrap_or(base)))
    }

    /// The next acting call shows `text` instead of its own caption (a send that the skill
    /// announced as "Sending to Pranit").
    pub(crate) fn hint(&self, text: &str) {
        *self.hint.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((self.fit(text), Instant::now()));
    }

    /// Cut to the limit at a word, with an ellipsis; control characters become spaces.
    pub(crate) fn fit(&self, s: &str) -> String {
        clip_caption(s, self.max)
    }

    fn recent_app(&self) -> Option<String> {
        self.last_app
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|(_, t)| t.elapsed() <= APP_MEMORY)
            .map(|(a, _)| a.clone())
    }

    fn base_caption(&self, name: &str, a: &Value) -> Option<String> {
        let s = |k: &str| {
            a.get(k)
                .and_then(Value::as_str)
                .map(clean)
                .filter(|v| !v.is_empty())
        };
        let b = |k: &str| a.get(k).and_then(Value::as_bool);
        let n = |k: &str| {
            a.get(k)
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
        };
        let on_off = |v: Option<bool>| match v {
            Some(true) => " on",
            Some(false) => " off",
            None => "",
        };
        let with = |verb: &str, target: Option<String>| match target {
            Some(t) => self.join(verb, &t),
            None => verb.trim_end().to_string(),
        };
        Some(match name {
            "app_open" => with("Opening ", s("app")),
            "app_quit" => with("Closing ", s("app")),
            "app_focus" => with("Switching to ", s("app")),
            "app_hide" => with("Hiding ", s("app")),
            "audio_set_volume" => format!("Volume {}%", n("percent")?.clamp(0, 100)),
            "audio_change_volume" => {
                let d = n("delta")?;
                format!("Volume {} {}", if d < 0 { "down" } else { "up" }, d.abs())
            }
            "audio_mute" => if b("muted").unwrap_or(true) {
                "Muting"
            } else {
                "Unmuting"
            }
            .into(),
            "audio_set_output_device" => with("Output: ", s("device")),
            "display_set_brightness" => format!("Brightness {}%", n("percent")?.clamp(0, 100)),
            "display_change_brightness" => if n("delta")? < 0 {
                "Dimmer"
            } else {
                "Brighter"
            }
            .into(),
            "display_set_dark_mode" => format!("Dark mode{}", on_off(b("enabled"))),
            "display_set_night_light" => format!("Night light{}", on_off(b("enabled"))),
            "system_toggle" => format!("{}{}", pretty(&s("feature")?), on_off(b("enabled"))),
            "system_lock" => "Locking the screen".into(),
            "system_sleep" => "Going to sleep".into(),
            "system_screenshot" => "Taking a screenshot".into(),
            "settings_open" => match s("pane") {
                Some(p) => self.join("Settings: ", &pretty(&p)),
                None => "Opening Settings".into(),
            },
            "dock_remove" => with("Removing from Dock: ", s("app")),
            "dock_add" => with("Adding to Dock: ", s("app")),
            "window_focus" => with("Focusing ", s("app")),
            "window_close" => "Closing a window".into(),
            "window_minimize" => with("Minimizing ", s("app")),
            "window_maximize" => with("Maximizing ", s("app")),
            "window_move_to_display" => "Moving window".into(),
            "window_arrange" => "Arranging windows".into(),
            "browser_tab_switch" => "Switching tab".into(),
            "browser_tab_close" => "Closing tab".into(),
            "browser_tab_new" | "browser_open_url" => match s("url").and_then(|u| host_of(&u)) {
                Some(h) => self.join("Opening ", &h),
                None if name == "browser_tab_new" => "New tab".into(),
                None => "Opening a page".into(),
            },
            "browser_reload" => "Reloading".into(),
            "media_play_pause" => "Play or pause".into(),
            "media_next" => "Next track".into(),
            "media_previous" => "Previous track".into(),
            "camera_open" => "Opening the camera".into(),
            "file_open" => "Opening a file".into(),
            "file_reveal" => "Showing in Finder".into(),
            "file_search" => "Searching files".into(),
            "ui_click" => match (
                a.get("button").and_then(Value::as_str),
                n("count").unwrap_or(1),
            ) {
                (Some("right"), _) => "Right-clicking".into(),
                (_, c) if c >= 2 => "Double-clicking".into(),
                _ => "Clicking".into(),
            },
            "ui_type" => match self.recent_app() {
                Some(app) => self.join("Typing in ", &app),
                None => "Typing".into(),
            },
            "ui_key" => match s("chord") {
                Some(c) if c.chars().count() > 1 => format!("Pressing {}", pretty_chord(&c)),
                _ => "Pressing a key".into(),
            },
            "ui_scroll" => match n("dy") {
                Some(d) if d > 0 => "Scrolling down".into(),
                Some(d) if d < 0 => "Scrolling up".into(),
                _ => "Scrolling".into(),
            },
            "ui_move" => "Moving".into(),
            "ui_drag" => "Dragging".into(),
            "ui_swipe" => match s("direction") {
                Some(d) => format!("Swiping {}", d.to_lowercase()),
                None => "Swiping".into(),
            },
            "menu_select" => {
                let last = a
                    .get("path")
                    .and_then(|p| p.as_array().and_then(|v| v.last()).or(Some(p)))
                    .and_then(Value::as_str)
                    .map(|p| clean(p.rsplit(['>', '/']).next().unwrap_or(p)))
                    .filter(|p| !p.is_empty());
                with("Menu: ", last)
            }
            "menubar_click" => with("Opening ", s("item")),
            "control_center" => match s("item") {
                Some(i) => self.join("Control Center: ", &i),
                None => "Control Center".into(),
            },
            "device_nav" => match s("target").as_deref() {
                Some("back") => "Going back".into(),
                Some("home") => "Going home".into(),
                Some("recents") => "Recent apps".into(),
                _ => return None,
            },
            // Reads and observations show nothing: they never draw the cursor.
            _ => return None,
        })
    }

    /// `verb` + `target`, the target cut first so the verb always survives.
    fn join(&self, verb: &str, target: &str) -> String {
        let room = self.max.saturating_sub(verb.chars().count()).max(3);
        format!("{verb}{}", clip_caption(target, room))
    }

    /// The caption for a confirmation question: what is asked, never that something was asked.
    pub(crate) fn for_question(&self, items: &[String], text: &str) -> String {
        let first = items
            .first()
            .map(|i| clean(i))
            .filter(|i| !i.is_empty())
            .map(|i| {
                format!(
                    "{}?",
                    capitalise(i.trim_end_matches(['?', '.']).to_string())
                )
            });
        [first, Some(clean(text))]
            .into_iter()
            .flatten()
            .find(|c| !c.is_empty() && !sensitive(c))
            .map_or_else(|| "Say yes or no?".into(), |c| clip_caption(&c, REPLY_MAX))
    }

    /// The caption of a finished request that has no action to carry one, `None` for nothing.
    /// A reply that fits is shown as it is; a longer one gets a short form.
    pub(crate) fn for_report(&self, rep: &RequestReport) -> Option<String> {
        match rep.route {
            Route::Reply => {
                let text = clean(rep.reply.as_deref().unwrap_or(&rep.message));
                if text.is_empty() {
                    return None;
                }
                // The question itself, in its short form when there is one: it is answered from
                // the pill, not from the terminal.
                let said = rep.ask.clone().unwrap_or(text);
                let short = said.trim_end_matches('.').to_string();
                if sensitive(&short) {
                    return short
                        .ends_with('?')
                        .then(|| "Which one do you mean?".into());
                }
                Some(clip_caption(&short, REPLY_MAX))
            }
            Route::Refused => Some("Didn't do that".into()),
            Route::Cancelled => Some("Stopped".into()),
            Route::Error => Some("Something went wrong".into()),
            Route::Fast | Route::Planner | Route::Screen | Route::Skill => {
                // An action that ran carried its own caption; a failed one says so.
                let last = rep.calls.iter().rev().find(|c| c.ok.is_some());
                last.is_some_and(|c| c.ok == Some(false))
                    .then(|| "That didn't work".into())
            }
            Route::Ignored => None,
        }
    }
}

/// The app an app-level call named, to remember for "Typing in Notes".
fn app_of(name: &str, args: &Value) -> Option<String> {
    if !matches!(name, "app_open" | "app_focus" | "window_focus") {
        return None;
    }
    args.get("app")
        .and_then(Value::as_str)
        .map(clean)
        .filter(|a| !a.is_empty())
}

/// One line without control characters or runs of spaces.
fn clean(s: &str) -> String {
    s.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn capitalise(s: String) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// `wifi` -> `Wifi`, `night_light` -> `Night light`.
fn pretty(s: &str) -> String {
    capitalise(s.replace(['_', '-'], " "))
}

/// `cmd+shift+t` -> `Cmd+Shift+T`.
fn pretty_chord(c: &str) -> String {
    c.split('+')
        .map(|p| {
            let p = p.trim();
            if p.chars().count() == 1 {
                p.to_uppercase()
            } else {
                capitalise(p.to_lowercase())
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// The host of a web address, nothing else: no path, query, user or port.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next()?;
    let host = auth.rsplit('@').next()?;
    let host = host.split(':').next()?.trim_start_matches("www.");
    let host = host.trim_start_matches("WWW.");
    (host.contains('.') && !host.contains(' ') && host.len() <= 80).then(|| host.to_lowercase())
}

/// Text that might carry a secret or screen content: never shown as it is.
fn sensitive(s: &str) -> bool {
    let low = s.to_lowercase();
    if s.contains('@')
        || ["password", "passcode", "token", "secret", "otp"]
            .iter()
            .any(|w| low.contains(w))
    {
        return true;
    }
    let mut run = 0;
    for c in s.chars() {
        run = if c.is_ascii_digit() { run + 1 } else { 0 };
        if run >= 5 {
            return true;
        }
    }
    false
}

/// `s` on one line, at most `max` characters: cut at a word with an ellipsis, or in the middle
/// of a single long word.
pub(crate) fn clip_caption(s: &str, max: usize) -> String {
    let one = clean(s);
    if one.chars().count() <= max {
        return one;
    }
    let keep = max.saturating_sub(1);
    let head: String = one.chars().take(keep).collect();
    let next_is_space = one.chars().nth(keep).is_some_and(|c| c == ' ');
    // Cut at the last space inside the limit, unless that would leave almost nothing.
    let cut = match head.rfind(' ') {
        _ if next_is_space => head.clone(),
        Some(i) if i >= keep / 3 => head[..i].to_string(),
        _ => head.clone(),
    };
    let cut = cut.trim_end_matches([' ', ',', ';', ':', '-', '.']);
    format!("{cut}{ELLIPSIS}")
}

/// Wraps the confirmer: the question is shown under the cursor as it is asked.
pub(crate) struct CaptionConfirmer {
    pub inner: Arc<dyn Confirmer>,
    pub mcp: Arc<McpClient>,
    pub caps: Arc<Captions>,
}

#[async_trait::async_trait]
impl Confirmer for CaptionConfirmer {
    async fn confirm(
        &self,
        prompt: &ConfirmPrompt,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Answer {
        let cap = self.caps.for_question(&prompt.items, &prompt.text);
        self.mcp.notify_caption(&cap).await;
        self.inner.confirm(prompt, timeout, cancel).await
    }
}

impl Agent {
    /// Shows a short caption for a finished request that has no action to carry one: a reply, a
    /// refusal, a stop. One notification line, nothing awaited from the executor.
    pub(super) async fn caption_reply(&self, rep: &RequestReport) {
        if let Some(c) = self.captions.as_ref().and_then(|c| c.for_report(rep)) {
            self.mcp.notify_caption(&c).await;
            return;
        }
        // "Uh" is no answer: the question comes up again.
        let standing = (rep.route == Route::Ignored)
            .then(|| self.standing_question())
            .flatten();
        if let Some(q) = standing {
            self.mcp.notify_caption(&q).await;
        }
    }

    /// The next acting call shows `text` as its caption.
    pub(super) fn caption_hint(&self, text: &str) {
        if let Some(c) = &self.captions {
            c.hint(text);
        }
    }
}

impl Agent {
    /// The "working" mark at the agent cursor, from the end of speech until the reply.
    pub async fn show_busy(&self, on: bool) {
        self.mcp.notify_busy(on).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn caps() -> Captions {
        Captions::new(32)
    }

    fn cap(name: &str, args: Value) -> Option<String> {
        caps().for_call(name, &args)
    }

    #[test]
    fn actions_get_short_captions() {
        assert_eq!(
            cap("app_open", json!({"app": "Notes"})).unwrap(),
            "Opening Notes"
        );
        assert_eq!(
            cap(
                "browser_open_url",
                json!({"url": "https://www.youtube.com/watch?v=abc&t=3"})
            )
            .unwrap(),
            "Opening youtube.com"
        );
        assert_eq!(
            cap("audio_set_volume", json!({"percent": 150})).unwrap(),
            "Volume 100%"
        );
        assert_eq!(
            cap("audio_change_volume", json!({"delta": -20})).unwrap(),
            "Volume down 20"
        );
        assert_eq!(
            cap("audio_mute", json!({"muted": false})).unwrap(),
            "Unmuting"
        );
        assert_eq!(
            cap("display_set_dark_mode", json!({"enabled": true})).unwrap(),
            "Dark mode on"
        );
        assert_eq!(
            cap(
                "system_toggle",
                json!({"feature": "night_light", "enabled": false})
            )
            .unwrap(),
            "Night light off"
        );
        assert_eq!(
            cap("ui_click", json!({"ref": "e3", "button": "right"})).unwrap(),
            "Right-clicking"
        );
        assert_eq!(
            cap("ui_click", json!({"x": 1, "y": 2, "count": 2})).unwrap(),
            "Double-clicking"
        );
        assert_eq!(
            cap("ui_scroll", json!({"dy": -300})).unwrap(),
            "Scrolling up"
        );
        assert_eq!(
            cap("ui_key", json!({"chord": "cmd+shift+t"})).unwrap(),
            "Pressing Cmd+Shift+T"
        );
        assert_eq!(
            cap("menu_select", json!({"path": ["File", "Export", "PDF"]})).unwrap(),
            "Menu: PDF"
        );
        assert_eq!(
            cap("device_nav", json!({"target": "back"})).unwrap(),
            "Going back"
        );
    }

    #[test]
    fn reads_show_nothing() {
        for t in [
            "ui_tree",
            "screen_capture",
            "app_list_running",
            "window_list",
            "audio_get_volume",
            "browser_tab_list",
            "menu_list",
            "perception_poll",
            "attention_read",
            "device_info",
            "app_list_installed",
            "display_get_brightness",
            "dock_list",
            "no_such_tool",
        ] {
            assert_eq!(cap(t, json!({})), None, "{t}");
        }
    }

    #[test]
    fn typed_text_and_passwords_never_show() {
        let c = caps();
        let all = [
            c.for_call("ui_type", &json!({"text": "hunter2 my secret"})),
            c.for_call("ui_key", &json!({"chord": "x"})),
            c.for_call("ui_key", &json!({"chord": "7"})),
            c.for_call("file_open", &json!({"path": "/Users/me/Taxes 2025.pdf"})),
            c.for_call("file_search", &json!({"query": "bank statement"})),
            c.for_call(
                "browser_open_url",
                &json!({"url": "https://user:pw@example.com:8443/a?token=zzz"}),
            ),
        ];
        let joined = all.iter().flatten().cloned().collect::<Vec<_>>().join("|");
        for bad in [
            "hunter2", "secret", "Taxes", "bank", "token", "zzz", "pw", "8443", "/Users",
        ] {
            assert!(!joined.contains(bad), "{bad} leaked into {joined}");
        }
        assert_eq!(all[0].as_deref(), Some("Typing"));
        assert_eq!(all[1].as_deref(), Some("Pressing a key"));
        assert_eq!(all[5].as_deref(), Some("Opening example.com"));
    }

    #[test]
    fn typing_names_the_app_the_agent_just_opened() {
        let c = caps();
        assert_eq!(
            c.for_call("ui_type", &json!({"text": "hi"})).unwrap(),
            "Typing"
        );
        c.for_call("app_open", &json!({"app": "Notes"}));
        assert_eq!(
            c.for_call("ui_type", &json!({"text": "hi"})).unwrap(),
            "Typing in Notes"
        );
        c.for_call("window_focus", &json!({"app": "Messages"}));
        assert_eq!(
            c.for_call("ui_type", &json!({"text": "hi"})).unwrap(),
            "Typing in Messages"
        );
    }

    #[test]
    fn a_hint_replaces_the_next_caption_once() {
        let c = caps();
        c.hint("Sending to Pranit");
        assert_eq!(
            c.for_call("ui_key", &json!({"chord": "enter"})).unwrap(),
            "Sending to Pranit"
        );
        assert_eq!(
            c.for_call("ui_key", &json!({"chord": "enter"})).unwrap(),
            "Pressing Enter"
        );
        // a read never uses it up
        c.hint("Sending to Pranit");
        assert_eq!(c.for_call("ui_tree", &json!({})), None);
        assert_eq!(
            c.for_call("ui_click", &json!({"ref": "e1"})).unwrap(),
            "Sending to Pranit"
        );
    }

    #[test]
    fn captions_are_cut_at_a_word_with_an_ellipsis() {
        assert_eq!(
            clip_caption("Opening Visual Studio Code", 32),
            "Opening Visual Studio Code"
        );
        let c = clip_caption("Opening the quarterly planning spreadsheet", 32);
        assert!(c.chars().count() <= 32, "{c}");
        assert_eq!(c, "Opening the quarterly planning\u{2026}");
        let c = clip_caption(
            "Supercalifragilisticexpialidocious_word_that_never_ends",
            20,
        );
        assert_eq!(c.chars().count(), 20);
        assert!(c.ends_with(ELLIPSIS));
        assert_eq!(clip_caption("a\nb\t c", 32), "a b c");
        assert_eq!(clip_caption("", 32), "");
    }

    #[test]
    fn a_long_app_name_is_cut_before_the_verb() {
        let c = cap(
            "app_open",
            json!({"app": "Some Extremely Long Application Name Pro Edition"}),
        )
        .unwrap();
        assert!(c.starts_with("Opening "), "{c}");
        assert!(c.chars().count() <= 32, "{c}");
        assert!(c.ends_with(ELLIPSIS), "{c}");
    }

    #[test]
    fn a_smaller_limit_is_honoured_and_never_below_twelve() {
        let c = Captions::new(5);
        let t = c
            .for_call("app_open", &json!({"app": "Visual Studio Code"}))
            .unwrap();
        assert!(t.chars().count() <= 12, "{t}");
        let c = Captions::new(60);
        assert_eq!(
            c.for_call(
                "audio_set_output_device",
                &json!({"device": "MacBook Pro Speakers"})
            )
            .unwrap(),
            "Output: MacBook Pro Speakers"
        );
    }

    #[test]
    fn a_question_is_shown_and_never_only_that_one_was_asked() {
        let c = caps();
        assert_eq!(
            c.for_question(&["send to Pranit".into()], "long text"),
            "Send to Pranit?"
        );
        assert_eq!(
            c.for_question(
                &["quit every app that is currently open on this Mac".into()],
                "x"
            ),
            "Quit every app that is currently open on this Mac?"
        );
        assert_eq!(c.for_question(&[], "Which tab?"), "Which tab?");
        // a secret is not put on the screen
        assert_eq!(
            c.for_question(&["send 123456 to bank@x.com".into()], ""),
            "Say yes or no?"
        );
    }

    fn report(route: Route, reply: Option<&str>) -> RequestReport {
        let mut r = RequestReport::new("t".into(), "x".into());
        r.route = route;
        r.reply = reply.map(str::to_string);
        r.message = reply.unwrap_or("").to_string();
        r
    }

    #[test]
    fn replies_show_as_they_are() {
        let c = caps();
        let rep = |t: &str| c.for_report(&report(Route::Reply, Some(t)));
        assert_eq!(rep("Which tab?").unwrap(), "Which tab?");
        assert_eq!(rep("Already on.").unwrap(), "Already on");
        for t in [
            "Which of the three Safari windows do you mean exactly?",
            "I cannot do that on this Mac because it needs a feature that is off",
            "The page says the quarterly numbers went up by a lot this time",
        ] {
            assert_eq!(rep(t).as_deref(), Some(t));
        }
        let mut two = report(
            Route::Reply,
            Some("There are 2 with that name. Which one? 1, A. 2, B."),
        );
        two.ask = Some("A or B?".into());
        assert_eq!(c.for_report(&two).as_deref(), Some("A or B?"));
        assert!(rep(&"word ".repeat(80)).is_some_and(|t| t.chars().count() <= REPLY_MAX));
        // a secret and an empty reply show nothing
        assert_eq!(rep("Your code is 481516"), None);
        assert_eq!(rep("  "), None);
        assert_eq!(
            c.for_report(&report(Route::Refused, None)).unwrap(),
            "Didn't do that"
        );
        assert_eq!(
            c.for_report(&report(Route::Cancelled, None)).unwrap(),
            "Stopped"
        );
        assert_eq!(
            c.for_report(&report(Route::Error, None)).unwrap(),
            "Something went wrong"
        );
        assert_eq!(c.for_report(&report(Route::Ignored, None)), None);
    }

    #[test]
    fn an_action_request_adds_a_report_caption_only_when_it_failed() {
        let c = caps();
        let call = |ok| crate::report::ExecutedCall {
            tool: "app_open".into(),
            args: json!({}),
            ok: Some(ok),
            summary: String::new(),
            error_code: None,
            dry_run: false,
            ms: 1.0,
            snap: None,
            input_route: None,
            on: None,
        };
        let mut r = report(Route::Fast, None);
        r.calls.push(call(true));
        assert_eq!(c.for_report(&r), None);
        r.calls.push(call(false));
        assert_eq!(c.for_report(&r).unwrap(), "That didn't work");
    }

    #[test]
    fn host_parsing_keeps_only_the_host() {
        assert_eq!(host_of("youtube.com").as_deref(), Some("youtube.com"));
        assert_eq!(
            host_of("HTTP://WWW.Example.org/x").as_deref(),
            Some("example.org")
        );
        assert_eq!(
            host_of("https://a.b.co:99/p?q=1#f").as_deref(),
            Some("a.b.co")
        );
        assert_eq!(host_of("not a url"), None);
        assert_eq!(host_of("localhost"), None);
    }
}
