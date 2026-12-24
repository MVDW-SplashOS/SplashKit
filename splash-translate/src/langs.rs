//! The languages, and which letters they are written with.

use crate::models::Letters;

/// Code as the models have it, name, letters, and what `whatlang` calls it.
pub const LANGUAGES: &[(&str, &str, Letters, &str)] = {
    use Letters::*;
    &[
        ("af", "Afrikaans", Common, "afr"),
        ("ar", "Arabic", Arabic, "ara"),
        ("az", "Azerbaijani", Common, "aze"),
        ("be", "Belarusian", Slavic, "bel"),
        ("bg", "Bulgarian", Cyrillic, "bul"),
        ("bn", "Bengali", None, "ben"),
        ("bs", "Bosnian", Common, ""),
        ("ca", "Catalan", Common, "cat"),
        ("cs", "Czech", Common, "ces"),
        ("da", "Danish", Common, "dan"),
        ("de", "German", Common, "deu"),
        ("el", "Greek", Greek, "ell"),
        ("en", "English", Common, "eng"),
        ("es", "Spanish", Common, "spa"),
        ("et", "Estonian", Common, "est"),
        ("eu", "Basque", Common, ""),
        ("fa", "Persian", Arabic, "pes"),
        ("fi", "Finnish", Common, "fin"),
        ("fr", "French", Common, "fra"),
        ("gl", "Galician", Common, ""),
        ("gu", "Gujarati", None, "guj"),
        ("he", "Hebrew", None, "heb"),
        ("hi", "Hindi", Devanagari, "hin"),
        ("hr", "Croatian", Common, "hrv"),
        ("hu", "Hungarian", Common, "hun"),
        ("id", "Indonesian", Common, "ind"),
        ("is", "Icelandic", Common, ""),
        ("it", "Italian", Common, "ita"),
        ("ja", "Japanese", Common, "jpn"),
        ("kn", "Kannada", None, "kan"),
        ("ko", "Korean", Korean, "kor"),
        ("lt", "Lithuanian", Common, "lit"),
        ("lv", "Latvian", Common, "lav"),
        ("ml", "Malayalam", None, "mal"),
        ("mr", "Marathi", Devanagari, "mar"),
        ("ms", "Malay", Common, ""),
        ("nb", "Norwegian Bokmål", Common, "nob"),
        ("nl", "Dutch", Common, "nld"),
        ("nn", "Norwegian Nynorsk", Common, ""),
        ("pl", "Polish", Common, "pol"),
        ("pt", "Portuguese", Common, "por"),
        ("ro", "Romanian", Common, "ron"),
        ("ru", "Russian", Slavic, "rus"),
        ("sk", "Slovak", Common, "slk"),
        ("sl", "Slovenian", Common, "slv"),
        ("sq", "Albanian", Common, ""),
        ("sr", "Serbian", Cyrillic, "srp"),
        ("sv", "Swedish", Common, "swe"),
        ("ta", "Tamil", Tamil, "tam"),
        ("te", "Telugu", Telugu, "tel"),
        ("th", "Thai", Thai, "tha"),
        ("tl", "Filipino", Common, "tgl"),
        ("tr", "Turkish", Common, "tur"),
        ("ug", "Uyghur", None, ""),
        ("uk", "Ukrainian", Slavic, "ukr"),
        ("ur", "Urdu", None, "urd"),
        ("vi", "Vietnamese", Common, "vie"),
        ("zh-Hans", "Chinese (Simplified)", Common, "cmn"),
        ("zh-Hant", "Chinese (Traditional)", Common, ""),
    ]
};

pub fn name(code: &str) -> &str {
    LANGUAGES.iter().find(|l| l.0 == code).map_or(code, |l| l.1)
}

pub fn letters(code: &str) -> Letters {
    LANGUAGES.iter().find(|l| l.0 == code).map_or(Letters::None, |l| l.2)
}

/// Read from right to left.
pub fn leftwards(code: &str) -> bool {
    ["ar", "fa", "he", "ug", "ur"].contains(&code)
}

/// The language of the user, from a locale like `nl_NL.UTF-8`.
pub fn of_locale(locale: &str) -> Option<&'static str> {
    let l = locale.split(['.', '@']).next()?;
    let code = match l {
        "zh_TW" | "zh_HK" | "zh_MO" => "zh-Hant",
        _ if l.starts_with("zh") => "zh-Hans",
        _ if l == "no" || l.starts_with("no_") => "nb",
        _ if l.starts_with("fil") => "tl",
        _ => l.split('_').next()?,
    };
    LANGUAGES.iter().find(|l| l.0 == code).map(|l| l.0)
}

/// What a text is written in. With few words it is a guess, so say which
/// languages are likely when that is known; none means all.
pub fn guess(text: &str, likely: &[&str]) -> Option<&'static str> {
    let known: Vec<_> = LANGUAGES.iter().filter(|l| !l.3.is_empty() && (likely.is_empty() || likely.contains(&l.0))).filter_map(|l| Some((l, whatlang::Lang::from_code(l.3)?))).collect();
    let find = |allow: Vec<whatlang::Lang>| {
        let info = whatlang::Detector::with_allowlist(allow).detect(text)?;
        known.iter().find(|k| k.1 == info.lang()).map(|k| (k.0 .0, info.script()))
    };
    let (mut code, script) = find(known.iter().map(|k| k.1).collect())?;
    // a language it was not asked about can be in other letters
    let written = whatlang::detect_script(text)?;
    if written != script {
        return None;
    }
    // hard to tell apart: Dutch, unless it has a word that only Afrikaans has
    if code == "af" && known.iter().any(|k| k.0 .0 == "nl") && !text.split(|c: char| !c.is_alphabetic()).any(|w| ["nie", "vir", "deur", "wees", "hierdie", "ek", "sal", "jy"].contains(&w.to_lowercase().as_str())) {
        code = "nl";
    }
    // these have letters that Russian does not
    if ["be", "uk"].contains(&code) && known.iter().any(|k| k.0 .0 == "ru") && !text.to_lowercase().contains(['і', 'ї', 'є', 'ґ', 'ў']) {
        code = "ru";
    }
    if code == "zh-Hans" && text.chars().filter(|c| "這個們來時說國對會學為發長東車門開關電話馬魚鳥麵號業務經濟區請點單買賣".contains(*c)).count() > 0 && (likely.is_empty() || likely.contains(&"zh-Hant")) {
        return Some("zh-Hant");
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales() {
        for (l, c) in [("nl_NL.UTF-8", Some("nl")), ("zh_TW", Some("zh-Hant")), ("zh_CN.UTF-8", Some("zh-Hans")), ("no_NO", Some("nb")), ("en", Some("en")), ("C.UTF-8", None), ("", None)] {
            assert_eq!(of_locale(l), c, "{l}");
        }
        assert!(LANGUAGES.windows(2).all(|w| w[0].0 < w[1].0), "in order, and each once");
        assert!(LANGUAGES.iter().all(|l| l.3.is_empty() || whatlang::Lang::from_code(l.3).is_some()));
    }

    #[test]
    fn guesses() {
        for (t, l) in [
            ("Het is verboden om hier je fiets neer te zetten.", "nl"),
            ("Geen toegang voor bezoekers", "nl"),
            ("Hierdie pad is vir motors, nie vir fietse nie", "af"),
            ("Das Betreten der Baustelle ist verboten.", "de"),
            ("Il est interdit de fumer dans cette pièce.", "fr"),
            ("関係者以外立入禁止です", "ja"),
            ("Вход только для персонала", "ru"),
            ("Вхід лише для персоналу", "uk"),
            ("請勿在這裡停車，謝謝", "zh-Hant"),
        ] {
            assert_eq!(guess(t, &[]), Some(l), "{t}");
        }
        assert_eq!(guess("Pas op voor de hond", &["nl", "ja"]), Some("nl"));
        assert_eq!(guess("12:30", &[]), None);
    }
}
