//! Translations. English is the key itself; other languages live in `locales/*.json`,
//! so a translation can be corrected without touching the code.
//!
//! The language is a signal: every text read through `t` redraws when it changes.

use std::cell::OnceCell;
use std::collections::HashMap;

use leptos::prelude::*;

const ITALIAN: &str = include_str!("../locales/it.json");
/// Where the choice is kept between runs (the same key the earlier interface used).
const STORAGE_KEY: &str = "emails.language";

thread_local! {
    static LANGUAGE: OnceCell<RwSignal<&'static str>> = const { OnceCell::new() };
    static IT: HashMap<String, String> = serde_json::from_str(ITALIAN).unwrap_or_default();
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The language chosen before, or the system's when none was.
fn initial() -> &'static str {
    match storage()
        .and_then(|s| s.get_item(STORAGE_KEY).ok().flatten())
        .as_deref()
    {
        Some("it") => return "it",
        Some("en") => return "en",
        _ => {}
    }
    let languages = web_sys::window()
        .map(|w| w.navigator().languages())
        .map(|l| l.to_vec())
        .unwrap_or_default();
    if languages
        .iter()
        .filter_map(|l| l.as_string())
        .any(|l| l.to_lowercase().starts_with("it"))
    {
        "it"
    } else {
        "en"
    }
}

/// Called once at start, inside the root of the interface.
pub fn init() {
    let language = initial();
    LANGUAGE.with(|cell| {
        cell.get_or_init(|| RwSignal::new(language));
    });
    set_document_language(language);
}

fn signal() -> RwSignal<&'static str> {
    LANGUAGE.with(|cell| *cell.get_or_init(|| RwSignal::new("en")))
}

fn set_document_language(language: &str) {
    if let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = root.set_attribute("lang", language);
    }
}

/// "en" or "it". Reading it inside a view makes the view follow the language.
pub fn language() -> &'static str {
    signal().get()
}

pub fn set_language(language: &str) {
    let language = if language == "it" { "it" } else { "en" };
    if let Some(s) = storage() {
        let _ = s.set_item(STORAGE_KEY, language);
    }
    set_document_language(language);
    signal().set(language);
}

pub fn is_italian() -> bool {
    language() == "it"
}

/// The text in the current language.
pub fn t(key: &str) -> String {
    if language() == "it" {
        if let Some(text) = IT.with(|map| map.get(key).cloned()) {
            return text;
        }
    }
    key.to_string()
}

/// The text with `{{name}}` places filled in.
pub fn tf(key: &str, values: &[(&str, &str)]) -> String {
    let mut text = t(key);
    for (name, value) in values {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

/// "1 message" or "3 messages" (and their translations, when the plural key exists).
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        tf(one, &[("count", "1")])
    } else {
        tf(many, &[("count", &n.to_string())])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_italian_file_is_valid() {
        let map: std::collections::HashMap<String, String> =
            serde_json::from_str(super::ITALIAN).unwrap();
        assert!(map.len() > 100);
        assert_eq!(map["Inbox"], "Posta in arrivo");
    }
}
