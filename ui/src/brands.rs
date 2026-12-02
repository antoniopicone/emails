//! Company logos (Simple Icons, CC0) and the names phishers borrow.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct Brand {
    pub title: String,
    /// Brand colour, without the #.
    pub hex: String,
    /// SVG path on a 24 by 24 grid.
    pub path: String,
    /// Mail domains this logo may be shown for; subdomains are included.
    pub domains: Vec<String>,
}

fn brands() -> &'static [Brand] {
    static BRANDS: OnceLock<Vec<Brand>> = OnceLock::new();
    BRANDS.get_or_init(|| {
        serde_json::from_str(include_str!("../data/brands.json")).unwrap_or_default()
    })
}

/// The part of an address after the @, in lower case.
pub fn domain_of(address: &str) -> String {
    address
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

/// The company whose logo may be shown for this address: its domain, or a parent of it,
/// is on the list. Matching is by domain only, never by the sender's name.
pub fn brand_for(address: &str) -> Option<&'static Brand> {
    let domain = domain_of(address);
    let labels: Vec<&str> = domain.split('.').collect();
    (0..labels.len().saturating_sub(1)).find_map(|i| {
        let candidate = labels[i..].join(".");
        brands()
            .iter()
            .find(|b| b.domains.contains(&candidate))
    })
}

/// True when a brand colour is light, so its logo needs a dark drawing on top.
pub fn is_light(hex: &str) -> bool {
    let channel = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .unwrap_or(0) as f64
    };
    0.299 * channel(0) + 0.587 * channel(2) + 0.114 * channel(4) > 170.0
}

/// Companies without a logo here whose names are still worth protecting.
const WITHOUT_LOGO: &[(&str, &[&str])] = &[
    (
        "Microsoft",
        &[
            "microsoft.com",
            "microsoftonline.com",
            "office.com",
            "office365.com",
            "outlook.com",
            "live.com",
            "hotmail.com",
            "msn.com",
            "xbox.com",
            "sharepoint.com",
            "onedrive.com",
            "skype.com",
        ],
    ),
    (
        "Outlook",
        &["outlook.com", "microsoft.com", "live.com", "office.com"],
    ),
    (
        "Office 365",
        &[
            "office.com",
            "office365.com",
            "microsoft.com",
            "microsoftonline.com",
        ],
    ),
    ("OneDrive", &["onedrive.com", "microsoft.com", "live.com"]),
    ("SharePoint", &["sharepoint.com", "microsoft.com"]),
    (
        "Amazon",
        &[
            "amazon.com",
            "amazon.co.uk",
            "amazon.de",
            "amazon.fr",
            "amazon.it",
            "amazon.es",
            "amazon.nl",
            "amazon.ca",
            "amazon.com.au",
            "amazon.co.jp",
            "amazon.in",
            "amazonses.com",
            "amazonaws.com",
        ],
    ),
    ("iCloud", &["icloud.com", "apple.com"]),
    ("LinkedIn", &["linkedin.com"]),
    ("Adobe", &["adobe.com", "adobesign.com"]),
    ("DocuSign", &["docusign.com", "docusign.net"]),
    ("WeTransfer", &["wetransfer.com"]),
    ("Walmart", &["walmart.com"]),
    ("Norton", &["norton.com", "nortonlifelock.com"]),
    ("McAfee", &["mcafee.com"]),
    ("Swiss Post", &["post.ch", "swisspost.ch"]),
    ("PostFinance", &["postfinance.ch"]),
    ("UBS", &["ubs.com"]),
    ("La Poste", &["laposte.fr", "laposte.net"]),
    ("Royal Mail", &["royalmail.com"]),
];

/// Every company name the sender-name check looks for, with its domains.
pub fn impersonated() -> Vec<(String, Vec<String>)> {
    brands()
        .iter()
        .map(|b| (b.title.clone(), b.domains.clone()))
        .chain(
            WITHOUT_LOGO
                .iter()
                .map(|(t, d)| (t.to_string(), d.iter().map(|s| s.to_string()).collect())),
        )
        .collect()
}

/// Letters drawn alike, mapped to one of them (the idea of the Unicode "skeleton", UTS #39).
fn alike(c: char) -> Option<char> {
    Some(match c {
        'I' | '1' | '|' => 'l',
        '0' => 'o',
        '5' | '$' => 's',
        '@' => 'a',
        'а' | 'А' | 'α' | 'Α' => 'a',
        'в' | 'В' | 'β' | 'Β' => 'b',
        'е' | 'ё' | 'Е' | 'ε' | 'Ε' => 'e',
        'к' | 'К' | 'κ' | 'Κ' => 'k',
        'м' | 'М' | 'Μ' => 'm',
        'н' | 'һ' | 'Н' | 'Η' => 'h',
        'о' | 'О' | 'ο' | 'Ο' => 'o',
        'р' | 'Р' | 'ρ' | 'Ρ' => 'p',
        'с' | 'С' => 'c',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'у' | 'ү' | 'У' | 'Υ' => 'y',
        'х' | 'Х' | 'χ' | 'Χ' => 'x',
        'і' | 'ї' | 'ι' => 'i',
        'ј' | 'Ј' => 'j',
        'ӏ' | 'І' | 'Ι' => 'l',
        'ԁ' => 'd',
        'ԛ' => 'q',
        'ѕ' | 'Ѕ' => 's',
        'ԝ' => 'w',
        'ɡ' => 'g',
        'η' => 'n',
        'ν' => 'v',
        'υ' => 'u',
        'Ζ' => 'z',
        'Ν' => 'n',
        _ => return None,
    })
}

/// Combining marks (accents) left over after decomposition.
fn combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
}

/// Decompose accents and full-width forms (the browser's own NFKD).
fn decompose(text: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        String::from(js_sys::JsString::from(text).normalize("NFKD"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        text.to_string()
    }
}

/// A text as it looks rather than as it is spelt: accents removed, look-alike letters made
/// the same, lower case, "rn" read as "m" and "vv" as "w".
pub fn skeleton(text: &str) -> String {
    decompose(text)
        .chars()
        .filter(|c| !combining(*c))
        .map(|c| alike(c).unwrap_or(c))
        .collect::<String>()
        .to_lowercase()
        .replace("rn", "m")
        .replace("vv", "w")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_alike_spellings_share_a_skeleton() {
        assert_eq!(skeleton("PayPaI"), skeleton("paypal"));
        assert_eq!(skeleton("Micr0soft"), "microsoft");
        assert_eq!(skeleton("rnicrosoft"), "microsoft");
        assert_eq!(skeleton("Аpple"), "apple");
    }

    #[test]
    fn logos_follow_the_domain_only() {
        assert_eq!(
            brand_for("news@mail.google.com").map(|b| b.title.as_str()),
            Some("Google")
        );
        assert!(brand_for("google@evil.example").is_none());
        assert!(is_light("FFFFFF") && !is_light("000000"));
    }
}
