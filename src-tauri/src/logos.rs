//! Logos of the domains mail comes from, fetched from two open-source icon services and
//! kept in the (encrypted) database. Off unless the user switches it on.
//!
//! Only a registrable domain such as `repubblica.it` is ever sent: never an address, and
//! never a subdomain, which a sender could make unique per recipient. Personal mail
//! providers are left out, since their logo says nothing about the sender.

use std::time::Duration;

use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension};

/// The setting that switches downloading on; anything but "on" means off.
pub const SETTING: &str = "sender_logos";

const DAY: i64 = 24 * 60 * 60;
/// How long a logo, or the knowledge that there is none, is kept: three months.
const KEEP: i64 = 90 * DAY;
/// After a service could not be reached or was not ready, ask again this much later.
const RETRY: i64 = 60 * 60;
/// Larger answers are not logos.
const MAX_BYTES: usize = 200 * 1024;

const SVG: &str = "image/svg+xml";
const PNG: &str = "image/png";

/// Providers of personal addresses, where the domain's logo would be the same for everyone.
const PERSONAL: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.com", "outlook.it", "hotmail.com", "hotmail.it", "live.com", "live.it", "msn.com",
    "yahoo.com", "yahoo.it", "ymail.com", "icloud.com", "me.com", "mac.com", "aol.com", "proton.me", "protonmail.com", "pm.me",
    "gmx.com", "gmx.net", "gmx.de", "mail.com", "zoho.com", "yandex.com", "libero.it", "virgilio.it", "tiscali.it", "alice.it",
    "tin.it", "inwind.it", "iol.it", "email.it", "fastwebnet.it", "web.de", "orange.fr", "free.fr",
];

/// The domain to ask about for this address, or None when nothing should be asked.
pub fn lookup_domain(address: &str) -> Option<String> {
    let (_, domain) = address.trim().rsplit_once('@')?;
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = domain.split('.').collect();
    let plain = |l: &&str| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if domain.len() > 253 || labels.len() < 2 || !labels.iter().all(plain) {
        return None;
    }
    let top = labels[labels.len() - 1];
    // IP addresses, and names that only exist inside a local network.
    if top.chars().all(|c| c.is_ascii_digit()) || ["local", "lan", "internal", "localhost", "home", "arpa", "invalid", "test", "onion"].contains(&top) {
        return None;
    }
    // The part someone registered, such as example.co.uk; a bare ending such as co.uk has none.
    let registrable = psl::domain_str(&domain)?.to_string();
    (!PERSONAL.contains(&registrable.as_str())).then_some(registrable)
}

/// A logo ready to be shown.
#[derive(Debug, PartialEq)]
pub struct Logo {
    pub mime: &'static str,
    pub image: Vec<u8>,
}

impl Logo {
    /// As an address an `<img>` can show. Pictures in an `<img>` run nothing and load nothing.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, base64::engine::general_purpose::STANDARD.encode(&self.image))
    }
}

#[derive(Debug, PartialEq)]
pub enum Answer {
    Found(Logo),
    /// The service knows there is no logo.
    Missing,
    /// No definite answer this time.
    Unreachable,
}

/// What is kept for a domain: None when nothing (or only something expired) is,
/// Some(None) when it is known to have no logo.
pub fn cached(conn: &Connection, domain: &str, now: i64) -> rusqlite::Result<Option<Option<Logo>>> {
    conn.query_row("SELECT mime, image FROM logos WHERE domain = ?1 AND expires_at > ?2", params![domain, now], |row| {
        let mime: Option<String> = row.get(0)?;
        let image: Option<Vec<u8>> = row.get(1)?;
        let mime = match mime.as_deref() {
            Some(SVG) => Some(SVG),
            Some(PNG) => Some(PNG),
            _ => None,
        };
        Ok(mime.zip(image).map(|(mime, image)| Logo { mime, image }))
    })
    .optional()
}

pub fn remember(conn: &Connection, domain: &str, answer: &Answer, now: i64) -> rusqlite::Result<()> {
    let (logo, keep) = match answer {
        Answer::Found(logo) => (Some(logo), KEEP),
        Answer::Missing => (None, KEEP),
        Answer::Unreachable => (None, RETRY),
    };
    conn.execute(
        "INSERT OR REPLACE INTO logos (domain, mime, image, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![domain, logo.map(|l| l.mime), logo.map(|l| &l.image), now + keep],
    )?;
    Ok(())
}

/// Forget every logo: the list of domains tells who has written.
pub fn forget_all(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM logos", [])?;
    Ok(())
}

fn client() -> reqwest::Result<reqwest::Client> {
    // reqwest is built without a bundled crypto provider; use the same one as the mail connections.
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    // A redirect may only tidy up the address on the same service.
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        let same = attempt.previous().first().is_some_and(|first| first.host_str() == attempt.url().host_str());
        if same && attempt.url().scheme() == "https" && attempt.previous().len() < 3 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::Client::builder().timeout(Duration::from_secs(10)).user_agent("emails").https_only(true).redirect(redirects).build()
}

async fn body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        out.extend_from_slice(&chunk);
        if out.len() > MAX_BYTES {
            return None;
        }
    }
    Some(out)
}

/// favicons.page (MIT): prefers the logo a domain publishes for mail (BIMI) and returns
/// an SVG it has rebuilt itself, on a rounded square.
async fn from_favicons_page(client: &reqwest::Client, domain: &str) -> Answer {
    let url = format!("https://favicons.page/color/{domain}/rounded/light");
    let Ok(response) = client.get(url).send().await else { return Answer::Unreachable };
    if !response.status().is_success() {
        return Answer::Unreachable;
    }
    // For a site without an icon it makes one up and says so; that is not a logo.
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    if header("x-icon-fallback").is_some() {
        let definite = matches!(header("x-icon-fallback-reason").as_deref(), Some("not-found" | "invalid-domain"));
        return if definite { Answer::Missing } else { Answer::Unreachable };
    }
    match body(response).await {
        Some(image) if image.starts_with(b"<svg") => Answer::Found(Logo { mime: SVG, image }),
        _ => Answer::Missing,
    }
}

/// Vemetric's favicon API (open source): a PNG of the site's own icon.
async fn from_vemetric(client: &reqwest::Client, domain: &str) -> Answer {
    let url = format!("https://favicon.vemetric.com/{domain}?size=64&format=png&default=none");
    let Ok(response) = client.get(url).send().await else { return Answer::Unreachable };
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Answer::Missing;
    }
    if !response.status().is_success() {
        return Answer::Unreachable;
    }
    match body(response).await {
        Some(image) if image.starts_with(b"\x89PNG\r\n\x1a\n") => Answer::Found(Logo { mime: PNG, image }),
        _ => Answer::Missing,
    }
}

/// Ask the services, the second only when the first has no logo.
pub async fn fetch(domain: &str) -> Answer {
    // A list of new senders must not turn into a burst of requests.
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let _turn = TURNS.acquire().await;
    let Ok(client) = client() else { return Answer::Unreachable };
    match from_favicons_page(&client, domain).await {
        found @ Answer::Found(_) => found,
        first => match from_vemetric(&client, domain).await {
            Answer::Missing if first == Answer::Missing => Answer::Missing,
            Answer::Missing => Answer::Unreachable,
            other => other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_company_domain_is_ever_asked_about() {
        assert_eq!(lookup_domain("news@u1234.mail.Repubblica.it").as_deref(), Some("repubblica.it"));
        assert_eq!(lookup_domain("a@shop.example.co.uk").as_deref(), Some("example.co.uk"));
        for none in ["someone@gmail.com", "a@libero.it", "a@192.168.1.1", "a@[::1]", "a@printer.local", "a@localhost", "a@co.uk", "a@bad_domain.com", "a@x.com/..", "nobody"] {
            assert_eq!(lookup_domain(none), None, "{none}");
        }
    }

    #[test]
    fn a_logo_and_its_absence_are_kept_three_months() {
        let conn = crate::store::open_in_memory().unwrap();
        let logo = Logo { mime: PNG, image: vec![1, 2, 3] };
        remember(&conn, "a.com", &Answer::Found(logo), 1000).unwrap();
        remember(&conn, "b.com", &Answer::Missing, 1000).unwrap();
        remember(&conn, "c.com", &Answer::Unreachable, 1000).unwrap();
        let later = 1000 + 89 * DAY;
        assert_eq!(cached(&conn, "a.com", later).unwrap().unwrap().unwrap().image, vec![1, 2, 3]);
        assert_eq!(cached(&conn, "b.com", later).unwrap(), Some(None));
        assert_eq!(cached(&conn, "c.com", later).unwrap(), None);
        assert_eq!(cached(&conn, "a.com", 1000 + KEEP).unwrap(), None);
        forget_all(&conn).unwrap();
        assert_eq!(cached(&conn, "a.com", 1000).unwrap(), None);
    }

    /// Talks to the real services: `cargo test -- --ignored logos_are_found`.
    #[tokio::test]
    #[ignore]
    async fn logos_are_found() {
        assert!(matches!(fetch("github.com").await, Answer::Found(_)));
        assert!(matches!(fetch("repubblica.it").await, Answer::Found(_)));
        assert_eq!(fetch("zq-no-such-domain-qzxv.com").await, Answer::Missing);
    }
}
