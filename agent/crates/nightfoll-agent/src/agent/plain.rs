//! Replies in plain words. The executor's summaries and the refusals carry refs, pixels, tool
//! names and rule codes; those belong to the log, and the user reads a sentence.

use super::*;
use crate::report::ExecutedCall;
use nf_screen::Element;
use regex::Regex;
use std::sync::LazyLock;

static REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\be\d+\b").unwrap());
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" ?\([a-z]+(\.[a-z_]+)+\)").unwrap());
static TECHNICAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\be\d+\b|\bat -?\d+,-?\d+|Scrolled by|^Pressed [a-z]+(\+|\.$)|\b[a-z]+_[a-z_]+\b")
        .unwrap()
});

fn label_of<'a>(r: &str, els: &'a [Element]) -> Option<&'a str> {
    els.iter()
        .find(|e| e.r#ref == r)
        .map(|e| e.label.trim())
        .filter(|l| !l.is_empty() && l.chars().count() <= 48)
}

/// What a finished call did, in words.
fn said(c: &ExecutedCall, els: &[Element]) -> String {
    let arg = |k: &str| c.args.get(k).and_then(Value::as_str);
    match c.tool.as_str() {
        "ui_click" => match arg("ref").and_then(|r| label_of(r, els)) {
            Some(l) => format!("Clicked {l}."),
            None => "Clicked it.".into(),
        },
        "ui_scroll" => {
            let n = |k: &str| c.args.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let way = match (n("dx"), n("dy")) {
                (_, y) if y > 0.0 => "down",
                (_, y) if y < 0.0 => "up",
                (x, _) if x > 0.0 => "right",
                (x, _) if x < 0.0 => "left",
                _ => arg("direction").unwrap_or("the page"),
            };
            format!("Scrolled {way}.")
        }
        "ui_key" => match arg("chord").unwrap_or("") {
            "return" | "enter" => "Pressed Enter.".into(),
            "escape" | "esc" => "Pressed Escape.".into(),
            "cmd+a" | "ctrl+a" => "Selected everything.".into(),
            "cmd+c" | "ctrl+c" => "Copied it.".into(),
            "cmd+v" | "ctrl+v" => "Pasted it.".into(),
            "cmd+x" | "ctrl+x" => "Cut it.".into(),
            "cmd+z" | "ctrl+z" => "Undid that.".into(),
            "cmd+f" | "ctrl+f" => "Opened Find.".into(),
            "cmd+t" | "ctrl+t" => "Opened a new tab.".into(),
            "cmd+w" | "ctrl+w" => "Closed it.".into(),
            "cmd+r" | "ctrl+r" => "Reloaded the page.".into(),
            "cmd+s" | "ctrl+s" => "Saved it.".into(),
            chord => format!("Pressed {}.", chord.replace('+', " ")),
        },
        _ => "Done.".into(),
    }
}

/// `message` with every technical summary of `calls` said in words and no ref or code left.
pub(super) fn message(message: &str, calls: &[ExecutedCall], els: &[Element]) -> String {
    let mut out = message.to_string();
    for c in calls {
        if c.ok == Some(true) && !c.summary.is_empty() && TECHNICAL.is_match(&c.summary) {
            out = out.replacen(&c.summary, &said(c, els), 1);
        }
    }
    let out = REF.replace_all(&out, |m: &regex::Captures<'_>| {
        label_of(&m[0], els).map_or_else(|| "it".to_string(), str::to_string)
    });
    CODE.replace_all(&out, "").into_owned()
}

impl Agent {
    /// Put the reply of a finished request into plain words.
    pub(super) fn say_plainly(&self, rep: &mut RequestReport) {
        let mut els = self.px.shown();
        els.extend(self.px.last_elements());
        els.extend(self.att_elements());
        rep.message = message(&rep.message, &rep.calls, &els);
        if let Some(r) = &rep.reply {
            rep.reply = Some(message(r, &rep.calls, &els));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(tool: &str, args: Value, summary: &str) -> ExecutedCall {
        ExecutedCall {
            tool: tool.into(),
            args,
            ok: Some(true),
            summary: summary.into(),
            error_code: None,
            dry_run: false,
            ms: 1.0,
            snap: None,
            input_route: None,
        }
    }

    #[test]
    fn replies_have_no_refs_pixels_or_codes() {
        let els = nf_screen::parse_tree("e25 Button \"Send\" @1,1,9,9");
        for (tool, args, summary, plain) in [
            (
                "ui_click",
                json!({"ref": "e25"}),
                "Clicked e25.",
                "Clicked Send.",
            ),
            (
                "ui_click",
                json!({"ref": "e99"}),
                "Clicked e99.",
                "Clicked it.",
            ),
            (
                "ui_key",
                json!({"chord": "cmd+f"}),
                "Pressed cmd+f.",
                "Opened Find.",
            ),
            (
                "ui_scroll",
                json!({"dy": -600}),
                "Scrolled by 0,-626 pixels at 720,421 in WhatsApp.",
                "Scrolled up.",
            ),
            (
                "browser_open_url",
                json!({}),
                "browser_open_url done",
                "Done.",
            ),
            ("app_open", json!({}), "Opened Safari.", "Opened Safari."),
        ] {
            assert_eq!(message(summary, &[call(tool, args, summary)], &els), plain);
        }
        assert_eq!(
            message(
                "I stopped before e25: the app changed (floor.target_drift).",
                &[],
                &els
            ),
            "I stopped before Send: the app changed."
        );
    }
}
