//! Spoken controls over the diary: "clear my history", "forget the last hour".

/// What the user asked to forget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forget {
    /// The whole diary.
    All,
    /// The last this many seconds.
    Last(i64),
}

fn norm(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse a request to clear the history. Matches only whole phrases about the diary ("clear my
/// history", "forget my activity history", "forget the last hour of history"), never "forget
/// that".
pub fn parse_forget(text: &str) -> Option<Forget> {
    let t = norm(text);
    let t = t.strip_prefix("please ").unwrap_or(&t);
    let t = t.strip_suffix(" please").unwrap_or(t);
    for p in [
        "clear my history",
        "clear the history",
        "clear history",
        "clear my activity history",
        "delete my history",
        "delete the history",
        "delete my activity history",
        "forget my history",
        "forget my activity history",
        "forget everything i did",
        "erase my history",
    ] {
        if t == p {
            return Some(Forget::All);
        }
    }
    let rest = t
        .strip_prefix("forget the last ")
        .or_else(|| t.strip_prefix("forget what i did in the last "))
        .or_else(|| t.strip_prefix("clear the last "))
        .or_else(|| t.strip_prefix("forget what i did the last "))?;
    let rest = rest
        .strip_suffix(" of history")
        .or_else(|| rest.strip_suffix(" of my history"))
        .or_else(|| rest.strip_suffix(" of activity"))
        .unwrap_or(rest);
    let mut it = rest.split(' ');
    let first = it.next()?;
    let (n, unit) = match first.parse::<i64>() {
        Ok(n) => (n, it.next()?),
        Err(_) => match first {
            "hour" | "minute" | "day" => (1, first),
            "couple" => (2, it.nth(1)?),
            "few" => (3, it.next()?),
            _ => return None,
        },
    };
    let unit_s = if unit.starts_with("minute") || unit == "min" || unit == "mins" {
        60
    } else if unit.starts_with("hour") {
        3600
    } else if unit.starts_with("day") {
        86_400
    } else {
        return None;
    };
    (n > 0 && it.next().is_none()).then_some(Forget::Last(n * unit_s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_diary_phrases() {
        assert_eq!(parse_forget("Clear my history."), Some(Forget::All));
        assert_eq!(parse_forget("please forget my history"), Some(Forget::All));
        assert_eq!(parse_forget("forget that"), None);
        assert_eq!(parse_forget("clear the cache"), None);
    }

    #[test]
    fn recent_spans() {
        assert_eq!(
            parse_forget("forget the last hour"),
            Some(Forget::Last(3600))
        );
        assert_eq!(
            parse_forget("forget the last 30 minutes"),
            Some(Forget::Last(1800))
        );
        assert_eq!(parse_forget("forget the last two hours"), None);
        assert_eq!(
            parse_forget("forget the last 2 hours of history"),
            Some(Forget::Last(7200))
        );
        assert_eq!(parse_forget("forget the last request"), None);
    }
}
