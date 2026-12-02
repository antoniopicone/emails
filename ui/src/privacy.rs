//! Checks that protect the reader. Everything runs on this computer on the message
//! itself; nothing is looked up online.

use std::sync::OnceLock;

use crate::brands::{self, domain_of};
use crate::i18n::tf;

/// The part of a host name that someone registered: "mail.shop.co.uk" gives "shop.co.uk".
/// It follows the Public Suffix List (built in), private part included, so sites on shared
/// hosting stay apart: "paypal.github.io" and "evil.github.io" are two different sites.
pub fn registrable(host: &str) -> String {
    let name = host.trim_end_matches('.').to_lowercase();
    psl::domain_str(&name).map(str::to_string).unwrap_or(name)
}

/// The registered name without its ending: "mail.paypal.co.uk" gives "paypal".
fn own_name(host: &str) -> String {
    let name = host.trim_end_matches('.').to_lowercase();
    match psl::domain(name.as_bytes()) {
        Some(domain) => {
            let full = String::from_utf8_lossy(domain.as_bytes()).into_owned();
            let suffix = String::from_utf8_lossy(domain.suffix().as_bytes()).into_owned();
            full.strip_suffix(&suffix)
                .map(|n| n.trim_end_matches('.').to_string())
                .unwrap_or(full)
        }
        None => name,
    }
}

fn public_suffix(host: &str) -> String {
    psl::suffix_str(&host.to_lowercase())
        .unwrap_or_default()
        .to_string()
}

/// The sender checks of a message, but only when they were made by `server`, the mail
/// server this account trusts. Results naming any other server may have been written by
/// the sender, so they count for nothing.
fn checks<'a>(auth: Option<&'a str>, server: Option<&str>) -> Option<Vec<(&'a str, &'a str)>> {
    let (auth, server) = (
        auth.filter(|a| !a.is_empty())?,
        server.filter(|s| !s.is_empty())?,
    );
    let parts: Vec<(&str, &str)> = auth
        .split(';')
        .map(|part| part.split_once('=').unwrap_or((part, "")))
        .collect();
    parts
        .iter()
        .any(|(k, v)| *k == "id" && *v == server)
        .then_some(parts)
}

fn get<'a>(parts: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    parts.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// True when the account's mail server confirmed the sender: DMARC passed, or without a
/// DMARC verdict the DKIM signature did.
pub fn sender_confirmed(auth: Option<&str>, server: Option<&str>) -> bool {
    let Some(result) = checks(auth, server) else {
        return false;
    };
    match get(&result, "dmarc") {
        Some(verdict) => verdict == "pass",
        None => get(&result, "dkim") == Some("pass"),
    }
}

/// A sentence when the account's mail server checked the sender and the checks failed.
pub fn auth_problem(auth: Option<&str>, server: Option<&str>) -> Option<String> {
    let result = checks(auth, server)?;
    let failed: Vec<String> = ["dmarc", "dkim", "spf"]
        .iter()
        .filter(|m| get(&result, m) == Some("fail"))
        .map(|m| m.to_uppercase())
        .collect();
    let dmarc = get(&result, "dmarc");
    if dmarc == Some("fail") || (dmarc.is_none() && !failed.is_empty()) {
        let list = match failed.as_slice() {
            [one] => one.clone(),
            [a, b] => format!("{a} and {b}"),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => String::new(),
        };
        return Some(tf("Your mail server could not confirm who sent this ({{list}} failed). The sender's address may be forged.", &[("list", &list)]));
    }
    None
}

/// Letters of other alphabets that look like Latin ones: Cyrillic "а", Greek "ο" and so on.
fn foreign_letter(c: char) -> bool {
    matches!(c as u32, 0x0370..=0x052f)
}

/// Decode one "xn--" label of an internet name (RFC 3492). The label unchanged if invalid.
fn from_punycode(label: &str) -> String {
    let Some(input) = label
        .strip_prefix("xn--")
        .or_else(|| label.strip_prefix("XN--"))
    else {
        return label.to_string();
    };
    let (basic, encoded) = match input.rfind('-') {
        Some(split) if split > 0 => (&input[..split], &input[split + 1..]),
        _ => ("", input),
    };
    let mut output: Vec<char> = basic.chars().collect();
    let (mut n, mut i, mut bias): (u32, u32, u32) = (128, 0, 72);
    let bytes = encoded.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let start = i;
        let mut weight: u32 = 1;
        let mut k: u32 = 36;
        loop {
            let Some(&code) = bytes.get(at) else {
                return label.to_string();
            };
            at += 1;
            let digit = match code {
                b'0'..=b'9' => u32::from(code - 22),
                b'A'..=b'Z' => u32::from(code - b'A'),
                b'a'..=b'z' => u32::from(code - b'a'),
                _ => return label.to_string(),
            };
            let Some(next) = digit.checked_mul(weight).and_then(|d| i.checked_add(d)) else {
                return label.to_string();
            };
            i = next;
            let t = if k <= bias {
                1
            } else if k >= bias + 26 {
                26
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            weight = match weight.checked_mul(36 - t) {
                Some(w) => w,
                None => return label.to_string(),
            };
            k += 36;
        }
        let length = output.len() as u32 + 1;
        let mut delta = if start == 0 {
            (i - start) / 700
        } else {
            (i - start) >> 1
        };
        delta += delta / length;
        let mut k = 0;
        while delta > 455 {
            delta /= 35;
            k += 36;
        }
        bias = k + (36 * delta) / (delta + 38);
        n += i / length;
        i %= length;
        let Some(c) = char::from_u32(n) else {
            return label.to_string();
        };
        if output.len() > 255 {
            return label.to_string();
        }
        output.insert(i as usize, c);
        i += 1;
    }
    output.into_iter().collect()
}

/// An internet name as people would read it: "xn--pypal-4ve.com" becomes "pаypal.com".
pub fn readable_host(host: &str) -> String {
    host.split('.')
        .map(from_punycode)
        .collect::<Vec<_>>()
        .join(".")
}

/// True for a name that mixes in letters of another alphabet under an ordinary ending.
pub fn look_alike(host: &str) -> bool {
    let readable = readable_host(host);
    let labels: Vec<&str> = readable.split('.').collect();
    let ending = labels.last().copied().unwrap_or_default();
    !ending.is_empty()
        && ending.chars().all(|c| c.is_ascii_alphabetic())
        && labels[..labels.len() - 1]
            .iter()
            .any(|l| l.chars().any(foreign_letter))
}

/// Words that often stand next to a company's name in a sender name.
const GENERIC: &str = "support team security service services billing account accounts customer customers care help helpdesk desk info notification notifications \
news newsletter alerts alert no-reply noreply no reply payments payment rewards store shop online official mail email inc llc ltd corp \
corporation company co the your my from via by at of and for department dept center centre admin administrator verification verify \
update updates message messages security-team protection fraud prevention member members services-team id login sign-in signin secure \
delivery deliveries shipping express parcel parcels order orders invoice invoices";

fn generic(word: &str) -> bool {
    GENERIC.split(' ').any(|g| g == word)
}

/// The words of a name, split on spaces and punctuation.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '$' || c == '|' || c == '@'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

struct Company {
    title: String,
    words: Vec<String>,
    /// (domain, registered name, its skeleton)
    names: Vec<(String, String, String)>,
}

fn companies() -> &'static Vec<Company> {
    static COMPANIES: OnceLock<Vec<Company>> = OnceLock::new();
    COMPANIES.get_or_init(|| {
        brands::impersonated()
            .into_iter()
            .filter(|(title, domains)| title.chars().count() >= 3 && !domains.is_empty())
            .map(|(title, domains)| Company {
                words: words_of(&title)
                    .iter()
                    .map(|w| brands::skeleton(w))
                    .collect(),
                names: domains
                    .iter()
                    .map(|d| (d.clone(), own_name(d), brands::skeleton(&own_name(d))))
                    .collect(),
                title,
            })
            .collect()
    })
}

/// True for a country ending such as ".be" or ".co.uk".
fn country_ending(domain: &str) -> bool {
    let suffix = public_suffix(domain);
    let last = suffix.rsplit('.').next().unwrap_or_default();
    let first = suffix.split('.').next().unwrap_or_default();
    let parts = suffix.split('.').count();
    last.len() == 2
        && last.chars().all(|c| c.is_ascii_lowercase())
        && (parts == 1 || (parts == 2 && ["co", "com", "org", "net", "ac", "gov"].contains(&first)))
}

/// The company a sender name claims to be, when its address does not belong to it.
fn claimed_brand(name: &str, domain: &str) -> Option<String> {
    let words = words_of(name);
    let plain: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let drawn: Vec<String> = words.iter().map(|w| brands::skeleton(w)).collect();
    for brand in companies() {
        let title = &brand.words;
        if title.is_empty() || title.len() > words.len() {
            continue;
        }
        for at in 0..=(words.len() - title.len()) {
            if !title.iter().enumerate().all(|(i, w)| drawn[at + i] == *w) {
                continue;
            }
            let rest_generic = plain
                .iter()
                .enumerate()
                .filter(|(i, _)| *i < at || *i >= at + title.len())
                .all(|(_, w)| generic(w));
            if !rest_generic {
                continue;
            }
            let own = brand.names.iter().any(|(d, n, _)| {
                domain == d
                    || domain.ends_with(&format!(".{d}"))
                    || (*n == own_name(domain) && country_ending(domain))
            });
            if !own {
                return Some(brand.title.clone());
            }
        }
    }
    None
}

/// A company domain that `domain` imitates with look-alike letters ("paypa1.com").
fn imitated_domain(domain: &str) -> Option<String> {
    let name = own_name(domain);
    let drawn = brands::skeleton(&name);
    if drawn.chars().count() < 4 {
        return None;
    }
    companies()
        .iter()
        .flat_map(|b| b.names.iter())
        .find(|(_, n, d)| *n != name && *d == drawn)
        .map(|(d, _, _)| d.clone())
}

/// The first email address written in a sender name, if any.
fn address_in(name: &str) -> Option<String> {
    name.split(|c: char| c.is_whitespace() || "<>()\"',;".contains(c))
        .find_map(|word| {
            let (local, domain) = word.split_once('@')?;
            let local_ok = !local.is_empty()
                && local
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._+-".contains(c));
            let labels: Vec<&str> = domain.split('.').collect();
            let domain_ok = labels.len() >= 2
                && labels.iter().all(|l| {
                    !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
                && labels
                    .last()
                    .is_some_and(|l| l.len() >= 2 && l.chars().all(|c| c.is_ascii_alphabetic()));
            (local_ok && domain_ok).then(|| word.to_string())
        })
}

/// A sender name that claims to be someone the address is not.
pub fn name_problem(name: &str, address: &str) -> Option<String> {
    let host = domain_of(address);
    let domain = registrable(&host);
    if !domain.contains('.') {
        return None;
    }
    if look_alike(&host) {
        return Some(tf(
            "The sender's address {{host}} contains letters from another alphabet that look like ordinary ones. This is a common way to imitate a known address.",
            &[("host", &readable_host(&host))],
        ));
    }
    if let Some(imitated) = imitated_domain(&domain) {
        return Some(tf(
            "The sender's address {{domain}} looks like {{imitated}} but is a different address. This is a common way to imitate a known address.",
            &[("domain", &domain), ("imitated", &imitated)],
        ));
    }
    if let Some(shown) = address_in(name) {
        if registrable(&domain_of(&shown)) != domain {
            return Some(tf("The sender's name shows the address {{shown}}, but this message came from {{address}}.", &[("shown", &shown), ("address", address)]));
        }
    }
    claimed_brand(name, &domain).map(|brand| tf("The sender's name says \"{{brand}}\", but the address {{address}} does not belong to {{brand}}.", &[("brand", &brand), ("address", address)]))
}

/// Query parameters that only exist to follow the reader around.
pub fn tracking_parameter(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    const EXACT: &[&str] = &[
        "fbclid",
        "gclid",
        "gclsrc",
        "dclid",
        "gbraid",
        "wbraid",
        "msclkid",
        "mc_cid",
        "mc_eid",
        "_hsenc",
        "_hsmi",
        "hsctatracking",
        "igshid",
        "mkt_tok",
        "oly_enc_id",
        "oly_anon_id",
        "vero_id",
        "vero_conv",
        "yclid",
        "twclid",
        "ttclid",
        "li_fat_id",
        "s_cid",
        "_openstat",
        "mkwid",
        "ml_subscriber",
        "ml_subscriber_hash",
        "wickedid",
        "ck_subscriber_id",
        "_ga",
        "_gl",
    ];
    let word = |rest: &str| rest.chars().all(|c| c.is_alphanumeric() || c == '_');
    EXACT.contains(&k.as_str())
        || k.strip_prefix("utm_")
            .is_some_and(|r| !r.is_empty() && word(r))
        || k.strip_prefix("__hs")
            .is_some_and(|r| !r.is_empty() && word(r))
        || k.strip_prefix("pk_")
            .is_some_and(|r| !r.is_empty() && word(r))
        || k.strip_prefix("piwik_")
            .is_some_and(|r| !r.is_empty() && word(r))
        || k.strip_prefix("trk").is_some_and(word)
}

/// Addresses that exist only to report that a message was opened.
pub fn tracker_address(src: &str) -> bool {
    let s = src.to_ascii_lowercase();
    let path_word = [
        "/open",
        "/track",
        "/tracking",
        "/pixel",
        "/beacon",
        "/wf/open",
        "/o.gif",
        "/t.gif",
        "/trk",
        "/e/o",
    ]
    .iter()
    .any(|w| {
        s.match_indices(w).any(|(i, _)| {
            s[i + w.len()..]
                .chars()
                .next()
                .is_none_or(|c| "/.?".contains(c))
        })
    });
    const HOSTS: &[&str] = &[
        "list-manage.com/track",
        "google-analytics.com",
        "doubleclick.net",
        "facebook.com/tr",
        "sendgrid.net/wf",
        "awstrack.me",
        "klclick",
        "mandrillapp.com/track",
        ".mcsv.net/",
        "sparkpostmail",
        "exct.net/open",
    ];
    path_word
        || HOSTS.iter().any(|h| s.contains(h))
        || (s.contains("mailgun.") && s.contains("/o/"))
        || (s.contains("hubspot")
            && s.split('/').any(|p| {
                p.len() >= 2 && p.starts_with('e') && p[1..].chars().all(|c| c.is_ascii_digit())
            }))
        || s.split('.').any(|label| {
            label.starts_with("cmail")
                && label[5..].starts_with(|c: char| c.is_ascii_digit())
                && s.contains(".com/t/")
        })
}

/// True when an inline style hides an element or shrinks it to nothing.
pub fn invisible_style(style: &str) -> bool {
    style.split(';').any(|declaration| {
        let Some((name, value)) = declaration.split_once(':') else {
            return false;
        };
        let (name, value) = (
            name.trim().to_ascii_lowercase(),
            value
                .trim()
                .to_ascii_lowercase()
                .replace("!important", "")
                .trim()
                .to_string(),
        );
        match name.as_str() {
            "display" => value == "none",
            "visibility" => value == "hidden",
            "opacity" => value.parse::<f64>().is_ok_and(|v| v == 0.0),
            "width" | "height" | "max-width" | "max-height" => {
                matches!(value.as_str(), "0" | "1" | "0px" | "1px")
            }
            _ => false,
        }
    })
}

/// A size attribute of 0, 1 or 2 pixels.
pub fn tiny_size(value: &str) -> bool {
    matches!(value.trim().trim_end_matches("px").trim(), "0" | "1" | "2")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cleaned {
    pub html: String,
    /// Hidden images removed because they report when the message is opened.
    pub pixels: usize,
    /// Links from which tracking parameters were removed.
    pub links: usize,
    /// Links whose text names one site while they lead to another: (shown, goes).
    pub mismatches: Vec<(String, String)>,
    /// Sites linked to whose names imitate ordinary letters with foreign ones.
    pub look_alikes: Vec<String>,
}

/// A host name written as a link's text ("www.paypal.com/login"), if that is all the text is.
fn shown_host(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let rest = rest
        .strip_prefix("HTTPS://")
        .or_else(|| rest.strip_prefix("HTTP://"))
        .unwrap_or(rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    if tail.contains(char::is_whitespace) {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let ok = labels.len() >= 2
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && labels
            .last()
            .is_some_and(|l| l.len() >= 2 && l.chars().all(|c| c.is_ascii_alphabetic()));
    ok.then(|| host.to_string())
}

/// Remove tracking from mail HTML and find misleading links. With `block_trackers`
/// off the HTML stays as it is and only the links are inspected.
pub fn clean_mail(html: &str, block_trackers: bool) -> Cleaned {
    let Some(doc) = crate::dom::parse(html) else {
        return Cleaned {
            html: html.to_string(),
            ..Default::default()
        };
    };
    let mut out = Cleaned::default();
    let mark = |link: &web_sys::Element| {
        let style = link.get_attribute("style").unwrap_or_default();
        let _ = link.set_attribute(
            "style",
            &format!("{style};text-decoration:none;border-bottom:2px solid #e0a23a"),
        );
    };
    if block_trackers {
        for img in crate::dom::all(&doc, "img") {
            let src = img.get_attribute("src").unwrap_or_default();
            let remote = src.len() >= 5
                && (src[..5].eq_ignore_ascii_case("http:")
                    || src
                        .get(..6)
                        .is_some_and(|s| s.eq_ignore_ascii_case("https:")));
            let tiny = ["width", "height"]
                .iter()
                .any(|a| img.get_attribute(a).is_some_and(|v| tiny_size(&v)))
                || invisible_style(&img.get_attribute("style").unwrap_or_default());
            if remote && (tiny || tracker_address(&src)) {
                img.remove();
                out.pixels += 1;
            }
        }
    }
    for link in crate::dom::all(&doc, "a[href]") {
        let Ok(target) = web_sys::Url::new(&link.get_attribute("href").unwrap_or_default()) else {
            continue;
        };
        if !matches!(target.protocol().as_str(), "http:" | "https:") {
            continue;
        }
        if block_trackers {
            let params = target.search_params();
            let keys: Vec<String> =
                js_sys::Array::from(&js_sys::Array::from(&params.keys().into()))
                    .iter()
                    .filter_map(|k| k.as_string())
                    .collect();
            let tracking: Vec<&String> = keys.iter().filter(|k| tracking_parameter(k)).collect();
            if !tracking.is_empty() {
                for key in tracking {
                    params.delete(key);
                }
                let _ = link.set_attribute("href", &target.href());
                out.links += 1;
            }
        }
        // Hovering shows where the link really goes.
        let _ = link.set_attribute("title", &target.href());
        let text = link.text_content().unwrap_or_default();
        let hostname = target.hostname();
        if let Some(shown) = shown_host(text.trim()) {
            if registrable(&shown) != registrable(&hostname)
                && !out
                    .mismatches
                    .iter()
                    .any(|(s, _)| s.eq_ignore_ascii_case(&shown))
            {
                out.mismatches
                    .push((shown.to_lowercase(), hostname.clone()));
                mark(&link);
            }
        }
        if look_alike(&hostname) {
            let name = readable_host(&hostname);
            if !out.look_alikes.contains(&name) {
                out.look_alikes.push(name);
            }
            mark(&link);
        }
    }
    out.html = crate::dom::body_html(&doc);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_trusted_server_confirms_a_sender() {
        let auth = Some("id=mx.example.com;spf=pass;dkim=pass;dmarc=pass");
        assert!(sender_confirmed(auth, Some("mx.example.com")));
        assert!(
            !sender_confirmed(auth, Some("mx.other.com")),
            "results written by someone else"
        );
        assert!(!sender_confirmed(auth, None));
        assert!(!sender_confirmed(
            Some("id=mx.example.com;dmarc=fail;dkim=pass"),
            Some("mx.example.com")
        ));
        assert!(sender_confirmed(
            Some("id=mx.example.com;dkim=pass"),
            Some("mx.example.com")
        ));
    }

    #[test]
    fn failed_checks_are_reported() {
        let problem =
            auth_problem(Some("id=mx;spf=fail;dkim=fail;dmarc=fail"), Some("mx")).unwrap();
        assert!(problem.contains("DMARC, DKIM and SPF failed"), "{problem}");
        assert!(auth_problem(Some("id=mx;dmarc=pass;spf=fail"), Some("mx")).is_none());
    }

    #[test]
    fn punycode_names_are_read_as_people_see_them() {
        assert_eq!(readable_host("xn--pypal-4ve.com"), "pаypal.com");
        assert!(look_alike("xn--pypal-4ve.com"));
        assert!(!look_alike("paypal.com"));
        assert_eq!(readable_host("xn--bcher-kva.example"), "bücher.example");
        assert_eq!(
            from_punycode("xn--!!!"),
            "xn--!!!",
            "invalid stays as it is"
        );
    }

    #[test]
    fn registered_names_follow_the_public_suffix_list() {
        assert_eq!(registrable("mail.shop.co.uk"), "shop.co.uk");
        assert_eq!(own_name("mail.paypal.co.uk"), "paypal");
        assert!(
            country_ending("paypal.be")
                && country_ending("shop.co.uk")
                && !country_ending("paypal.xyz")
        );
    }

    #[test]
    fn tracking_is_recognised() {
        assert!(
            tracking_parameter("utm_source")
                && tracking_parameter("fbclid")
                && tracking_parameter("trk")
        );
        assert!(!tracking_parameter("id") && !tracking_parameter("utm_"));
        assert!(tracker_address(
            "https://x.list-manage.com/track/open.php?u=1"
        ));
        assert!(tracker_address("https://mail.example.com/open?id=3"));
        assert!(!tracker_address("https://example.com/opening-hours.png"));
        assert!(
            invisible_style("display: none")
                && invisible_style("width:1px !important")
                && !invisible_style("width: 100px")
        );
    }

    #[test]
    fn a_name_showing_another_address_is_noticed() {
        assert!(name_problem("support@paypal.com", "x@evil.example").is_some());
        assert!(name_problem("Ann Smith", "ann@example.org").is_none());
    }
}
