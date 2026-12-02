//! Mail server rules shared with the engine.

/// True for a server on this computer, the only place an unencrypted connection may go.
/// Mirrors `ServerSettings::is_on_this_computer` in the engine.
pub fn is_on_this_computer(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_lowercase();
    if h == "localhost" {
        return true;
    }
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.octets()[0] == 127,
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback(),
        Err(_) => false,
    }
}

fn domain(address: &str) -> String {
    address
        .trim()
        .split_once('@')
        .map(|(_, d)| d.to_lowercase())
        .unwrap_or_default()
}

/// Proton's own domains, reached through Proton Mail Bridge.
pub fn is_proton_address(address: &str) -> bool {
    ["proton.me", "protonmail.com", "protonmail.ch", "pm.me"].contains(&domain(address).as_str())
}

/// Microsoft's own mail domains: only Microsoft's browser sign-in works there.
pub fn is_microsoft_address(address: &str) -> bool {
    let d = domain(address);
    let labels: Vec<&str> = d.split('.').collect();
    let country = |l: &str| l.len() == 2 && l.chars().all(|c| c.is_ascii_lowercase());
    d == "msn.com"
        || matches!(labels.as_slice(), [name, rest @ ..] if ["outlook", "hotmail", "live"].contains(name)
            && match rest { [one] => *one == "com" || country(one), [a, b] => (*a == "com" || *a == "co") && country(b), _ => false })
}

/// Google's own mail domains, which sign in with Google in the browser.
pub fn is_google_address(address: &str) -> bool {
    matches!(domain(address).as_str(), "gmail.com" | "googlemail.com")
}

/// Apple's own mail domains, the addresses of iCloud Mail.
pub fn is_apple_address(address: &str) -> bool {
    matches!(domain(address).as_str(), "icloud.com" | "me.com" | "mac.com")
}

/// The IMAP user name for iCloud Mail. Apple's servers know an @icloud.com, @me.com or
/// @mac.com mailbox by the part before the @; an address on the user's own domain
/// (iCloud+) signs in with the whole address.
pub fn apple_imap_username(address: &str) -> String {
    let address = address.trim();
    match address.split_once('@') {
        Some((name, _)) if is_apple_address(address) => name.to_string(),
        _ => address.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_is_local() {
        assert!(
            is_on_this_computer("localhost")
                && is_on_this_computer("127.0.0.1")
                && is_on_this_computer("[::1]")
        );
        assert!(
            !is_on_this_computer("192.168.1.1") && !is_on_this_computer("localhost.evil.example")
        );
        assert!(
            is_microsoft_address("a@outlook.com")
                && is_microsoft_address("a@hotmail.co.uk")
                && !is_microsoft_address("a@gmail.com")
        );
        assert!(
            is_google_address("A@Gmail.com ")
                && is_google_address("a@googlemail.com")
                && !is_google_address("a@gmail.com.evil.example")
        );
        assert!(is_apple_address("a@iCloud.com") && is_apple_address("a@me.com") && !is_apple_address("a@icloud.com.evil.example"));
        assert_eq!(apple_imap_username(" Ann@icloud.com"), "Ann");
        assert_eq!(apple_imap_username("ann@family.example"), "ann@family.example");
    }
}
