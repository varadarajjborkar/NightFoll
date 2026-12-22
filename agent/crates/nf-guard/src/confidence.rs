//! Planner confidence gate: the probability of the first token of the tool name the planner chose
//! and a threshold
//! calibrated on held-out cases so that asking stays rare for right answers.

/// The probability, 0 to 1, of the first token of the tool name in the generated text, or `None`
/// when the text has no tool call or the tokens do not cover it. `tokens` are the generated
/// tokens with their log probabilities, in order.
pub fn tool_choice(tokens: &[(String, f64)]) -> Option<f64> {
    let text: String = tokens.iter().map(|(t, _)| t.as_str()).collect();
    let start = ["<function=", "\"name\": \"", "\"name\":\"", "\"name\" : \""]
        .iter()
        .filter_map(|m| text.find(m).map(|i| i + m.len()))
        .min()?;
    let mut at = 0usize;
    for (tok, lp) in tokens {
        let end = at + tok.len();
        if end > start {
            return Some(lp.exp().clamp(0.0, 1.0));
        }
        at = end;
    }
    None
}

/// The result of choosing a threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    /// Ask when the confidence is below this.
    pub threshold: f64,
    /// Right answers that fall below it (asked needlessly).
    pub right_below: usize,
    /// Wrong answers that fall below it (caught).
    pub wrong_below: usize,
    /// Right answers in the sample.
    pub right: usize,
    /// Wrong answers in the sample.
    pub wrong: usize,
}

/// The highest threshold such that at most `max_right_below` of the right answers fall under it.
/// `samples` are `(confidence, was_right)`. The threshold sits between two sample values so a
/// value equal to a sample is never on the edge.
pub fn calibrate(samples: &[(f64, bool)], max_right_below: f64) -> Calibration {
    let right = samples.iter().filter(|s| s.1).count();
    let wrong = samples.len() - right;
    let allowed = (max_right_below * right as f64).floor() as usize;
    let mut rights: Vec<f64> = samples.iter().filter(|s| s.1).map(|s| s.0).collect();
    rights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // The (allowed+1)th lowest right confidence is the first one that may not fall below.
    let threshold = match rights.get(allowed) {
        Some(&v) => v,
        None => 1.0,
    };
    let below = |right_side: bool| {
        samples
            .iter()
            .filter(|s| s.1 == right_side && s.0 < threshold)
            .count()
    };
    Calibration {
        threshold,
        right_below: below(true),
        wrong_below: below(false),
        right,
        wrong,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(parts: &[(&str, f64)]) -> Vec<(String, f64)> {
        parts.iter().map(|(t, p)| (t.to_string(), p.ln())).collect()
    }

    #[test]
    fn the_first_token_of_the_tool_name_is_read_in_both_syntaxes() {
        let xml = toks(&[
            ("<tool_call>\n", 0.99),
            ("<function=", 0.98),
            ("ui", 0.62),
            ("_click", 0.9),
            (">", 0.99),
        ]);
        let c = tool_choice(&xml).unwrap();
        assert!((c - 0.62).abs() < 1e-9, "{c}");
        let json = toks(&[
            ("{\"", 0.99),
            ("name", 0.99),
            ("\": \"", 0.97),
            ("app_open", 0.41),
            ("\"", 1.0),
        ]);
        let c = tool_choice(&json).unwrap();
        assert!((c - 0.41).abs() < 1e-9, "{c}");
    }

    #[test]
    fn text_with_no_tool_call_has_no_confidence() {
        assert_eq!(tool_choice(&toks(&[("Sure", 0.9), (" thing", 0.8)])), None);
        assert_eq!(tool_choice(&[]), None);
    }

    #[test]
    fn the_threshold_leaves_the_allowed_share_of_right_answers_below() {
        let mut s: Vec<(f64, bool)> = (0..100).map(|i| (0.5 + i as f64 / 200.0, true)).collect();
        s.extend([(0.2, false), (0.3, false), (0.9, false)]);
        let c = calibrate(&s, 0.02);
        assert_eq!(c.right, 100);
        assert_eq!(c.wrong, 3);
        assert_eq!(c.right_below, 2);
        assert_eq!(c.wrong_below, 2);
        assert!((c.threshold - 0.51).abs() < 1e-9, "{}", c.threshold);
    }
}
