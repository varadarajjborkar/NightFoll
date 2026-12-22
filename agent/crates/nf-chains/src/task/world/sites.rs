//! The web of the mock world: what a search returns, what a pricing page holds, what a video page
//! shows. Everything is generated from the words of the query, so any site name works.

/// Title-case a query: "open router" -> "Open Router".
pub fn title_case(q: &str) -> String {
    q.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The domain a name or query most likely means: "open router" -> "openrouter.com". A query that
/// already looks like an address is kept.
pub fn domain_of(q: &str) -> String {
    let t = q.trim().to_lowercase();
    if !t.contains(' ') && t.contains('.') {
        return t.trim_start_matches("www.").to_string();
    }
    let slug: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
    format!("{slug}.com")
}

/// A small number from a name, for stable made-up prices.
fn seed(s: &str) -> u64 {
    s.bytes().fold(7u64, |a, b| {
        a.wrapping_mul(31).wrapping_add(u64::from(b)) % 1_000_003
    })
}

/// The rows of a results page for a query: (title, address without scheme).
pub fn results(q: &str) -> Vec<(String, String)> {
    let t = title_case(q);
    let d = domain_of(q);
    vec![
        (format!("{t} | Official site"), d.clone()),
        (format!("{t} Pricing"), format!("{d}/pricing")),
        (
            format!("{t} - Wikipedia"),
            "en.wikipedia.org/wiki".to_string(),
        ),
        (format!("{t} documentation"), format!("docs.{d}")),
        (format!("{t} reviews"), "reviews.example.org".to_string()),
        (
            format!("{t} alternatives"),
            "alternatives.example.net".to_string(),
        ),
    ]
}

/// The lines of a pricing page for a site: a heading, rows with prices, and some page furniture.
pub fn pricing_rows(domain: &str) -> Vec<String> {
    let s = seed(domain);
    let name = title_case(domain.split('.').next().unwrap_or(domain));
    let p = |k: u64| format!("${}.{:02}", 1 + (s + k * 13) % 9, (s * (k + 3)) % 100);
    vec![
        format!("{name} Pro | {} per million tokens", p(1)),
        format!("{name} Lite | {} per million tokens", p(2)),
        format!("{name} Max | {} per million tokens", p(3)),
        "Free tier: 20 requests a day".to_string(),
    ]
}

/// The results of a social search once it is sent: the account of that name first. None of
/// them is one of the suggestions, so picking a suggestion is not picking a result.
pub fn social_results(q: &str) -> Vec<String> {
    let t = title_case(q);
    vec![
        t.clone(),
        format!("{t} Community"),
        format!("{t} Daily"),
        format!("Ask {t}"),
    ]
}

/// Suggestions a social app shows while a query is typed.
pub fn suggestions(q: &str) -> Vec<String> {
    let t = title_case(q);
    vec![
        format!("{t} news"),
        format!("{t} live"),
        format!("{t} india"),
        format!("{t} today"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_name_becomes_a_domain_and_prices_are_stable() {
        assert_eq!(domain_of("open router"), "openrouter.com");
        assert_eq!(domain_of("www.example.org"), "example.org");
        assert_eq!(
            pricing_rows("openrouter.com"),
            pricing_rows("openrouter.com")
        );
        assert_ne!(pricing_rows("a.com"), pricing_rows("zeta.com"));
        assert_eq!(results("open router")[0].1, "openrouter.com");
        assert_eq!(title_case("open ROUTER"), "Open Router");
    }
}
