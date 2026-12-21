//! The script of a transcript.
//!
//! A speech model that is sure of the sounds but not of the language can answer in another
//! script: Parakeet heard "open preview" and wrote "Опен превью." (Cyrillic). Nothing downstream
//! reads that. When the configured language is written in the Latin alphabet and most letters of
//! the transcript are not, a Cyrillic transcript is transliterated to Latin ("Open prevyu.", the
//! vocabulary correction then snaps it to the app that is meant) and any other script is dropped
//! with a short "say again" by the caller. Pure text; no model.

/// What became of a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    /// Mostly Latin (or no letters): unchanged.
    Latin,
    /// Mostly Cyrillic: this is the transliteration.
    Transliterated(String),
    /// Mostly another script that cannot be read as Latin: nothing to act on.
    Foreign,
}

/// Language codes written in a script other than Latin: the guard stays out of their way.
const NON_LATIN: &[&str] = &[
    "ru", "uk", "bg", "sr", "mk", "be", "kk", "zh", "ja", "ko", "ar", "fa", "he", "hi", "bn", "ta",
    "te", "th", "el", "ka", "hy", "ur", "mr", "gu", "kn", "ml", "pa", "ne", "si", "my", "km", "lo",
];

/// Whether text of language `code` is written in the Latin alphabet.
pub fn is_latin_language(code: &str) -> bool {
    let c = code.trim().to_lowercase();
    let c = c.split(['-', '_']).next().unwrap_or("");
    !c.is_empty() && !NON_LATIN.contains(&c)
}

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{052F}').contains(&c)
}

fn translit(c: char) -> &'static str {
    match c.to_lowercase().next().unwrap_or(c) {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' | 'ґ' => "g",
        'д' => "d",
        'е' | 'э' | 'є' if c.to_lowercase().next() == Some('є') => "ye",
        'е' | 'э' => "e",
        'ё' => "yo",
        'ж' => "zh",
        'з' => "z",
        'и' | 'і' => "i",
        'ї' => "yi",
        'й' => "y",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "kh",
        'ц' => "ts",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "shch",
        'ы' => "y",
        'ю' => "yu",
        'я' => "ya",
        'ъ' | 'ь' => "",
        _ => "",
    }
}

/// Read the script of `text` for a Latin-script language.
pub fn guard(text: &str) -> Script {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return Script::Latin;
    }
    let latin = letters
        .iter()
        .filter(|c| c.is_ascii_alphabetic() || is_latin_ext(**c))
        .count();
    if latin * 2 >= letters.len() {
        return Script::Latin;
    }
    let cyr = letters.iter().filter(|c| is_cyrillic(**c)).count();
    let foreign = letters.len() - latin;
    if cyr * 2 < foreign {
        return Script::Foreign;
    }
    let mut out = String::with_capacity(text.len());
    let mut up_next = false;
    for c in text.chars() {
        if is_cyrillic(c) {
            let t = translit(c);
            if c.is_uppercase() || up_next {
                let mut it = t.chars();
                if let Some(f) = it.next() {
                    out.extend(f.to_uppercase());
                    out.push_str(it.as_str());
                }
                up_next = c.is_uppercase() && t.is_empty();
            } else {
                out.push_str(t);
            }
        } else {
            out.push(c);
        }
    }
    Script::Transliterated(out)
}

/// A Latin letter with a mark (é, ñ, ü ...): Latin Extended.
fn is_latin_ext(c: char) -> bool {
    ('\u{00C0}'..='\u{024F}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_transcript_is_transliterated_to_what_was_said() {
        // "open preview" in the demo came out in Cyrillic
        assert_eq!(
            guard("Опен превью."),
            Script::Transliterated("Open prevyu.".into())
        );
        for (cyr, lat) in [
            ("Опен сафари", "Open safari"),
            ("Клоуз зис таб", "Klouz zis tab"),
            ("Скролл даун", "Skroll daun"),
        ] {
            assert_eq!(guard(cyr), Script::Transliterated(lat.into()), "{cyr}");
        }
    }

    #[test]
    fn latin_and_mixed_text_is_left_alone() {
        for t in [
            "open preview",
            "Open Safari.",
            "ok",
            "",
            "123",
            "café menu",
            "open Яндекс browser please now",
        ] {
            assert_eq!(guard(t), Script::Latin, "{t}");
        }
    }

    #[test]
    fn another_script_is_foreign() {
        for t in ["プレビューを開いて", "افتح المعاينة", "打开预览", "ανοιξε"]
        {
            assert_eq!(guard(t), Script::Foreign, "{t}");
        }
    }

    #[test]
    fn the_guard_applies_to_latin_languages_only() {
        for l in ["en", "EN", "en-US", "es", "fr_CA", "de"] {
            assert!(is_latin_language(l), "{l}");
        }
        for l in ["ru", "zh-CN", "ja", "hi", "ar", ""] {
            assert!(!is_latin_language(l), "{l}");
        }
    }
}
