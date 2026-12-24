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
}
