//! Text decoding and locale detection on Linux.

pub fn legacy_ansi_codepage() -> u32 {
    65001
}

pub fn decode_text(raw: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(raw);
    cow.into_owned()
}

pub fn user_locale_is_turkish() -> bool {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            if !v.is_empty() {
                return v.to_ascii_lowercase().starts_with("tr");
            }
        }
    }
    false
}
