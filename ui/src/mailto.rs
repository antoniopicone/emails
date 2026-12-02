//! `mailto:` links found in mail open OpenWren's own composer, never another program.
//!
//! The link is written by the sender, so only what a person can see and change before
//! sending is taken: who it goes to, who is copied, the subject and the text. Everything
//! else (`bcc`, `attach`, extra headers) is dropped.

#[derive(Debug, Default, PartialEq)]
pub struct MailtoFields {
    pub to: String,
    pub cc: String,
    pub subject: String,
    /// Plain text, as written in the link.
    pub body: String,
}

const ADDRESS_LIMIT: usize = 1000;
const SUBJECT_LIMIT: usize = 300;
const BODY_LIMIT: usize = 5000;

/// Percent-decoding; "+" stays a plus sign, as in the earlier interface.
fn decode(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(byte) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| part.to_string())
}

/// Addresses, one line, with nothing that could start a new header.
fn addresses(parts: &[String]) -> String {
    let list: Vec<String> = parts
        .iter()
        .flat_map(|p| p.split(','))
        .map(|a| {
            a.chars()
                .filter(|c| !"\r\n\t<>\"".contains(*c))
                .collect::<String>()
                .trim()
                .to_string()
        })
        .filter(|a| {
            a.split_once('@').is_some_and(|(l, d)| {
                !l.is_empty()
                    && !d.is_empty()
                    && !a.contains(char::is_whitespace)
                    && !d.contains('@')
            })
        })
        .collect();
    list.join(", ").chars().take(ADDRESS_LIMIT).collect()
}

/// The fields of a `mailto:` link, or None when it is not one.
pub fn parse_mailto(url: &str) -> Option<MailtoFields> {
    let text = url.trim();
    if text.len() < 7 || !text[..7].eq_ignore_ascii_case("mailto:") {
        return None;
    }
    let rest = &text[7..];
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut to = vec![decode(path)];
    let mut cc = Vec::new();
    let (mut subject, mut body) = (String::new(), String::new());
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode(value);
        match decode(key).to_lowercase().as_str() {
            "to" => to.push(value),
            "cc" => cc.push(value),
            "subject" if subject.is_empty() => {
                subject = value
                    .split(['\r', '\n'])
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .chars()
                    .take(SUBJECT_LIMIT)
                    .collect()
            }
            "body" if body.is_empty() => {
                body = value
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .chars()
                    .take(BODY_LIMIT)
                    .collect()
            }
            _ => {} // ignored on purpose
        }
    }
    Some(MailtoFields {
        to: addresses(&to),
        cc: addresses(&cc),
        subject,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_what_a_person_can_see() {
        let m = parse_mailto("mailto:a@b.example?cc=c@d.example&subject=Hi%20there&body=Line%0Atwo&bcc=x@y.example&attach=/etc/passwd").unwrap();
        assert_eq!(
            m,
            MailtoFields {
                to: "a@b.example".into(),
                cc: "c@d.example".into(),
                subject: "Hi there".into(),
                body: "Line\ntwo".into()
            }
        );
        assert!(parse_mailto("https://example.com").is_none());
        let header = parse_mailto("mailto:a@b.example%0D%0ABcc:%20x@y.example").unwrap();
        assert!(!header.to.contains('\n'));
    }
}
