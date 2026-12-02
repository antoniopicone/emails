//! What changed since the version the user last saw, from CHANGELOG.md.

use crate::store::WhatsNew;

const CHANGELOG: &str = include_str!("../../CHANGELOG.md");

/// The "## 1.2.3" sections of the changelog and their "- " lines, in the order written.
pub fn releases(text: &str) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(version) = line
            .strip_prefix("## ")
            .map(str::trim)
            .filter(|v| numbers(v).is_some())
        {
            found.push((version.to_string(), Vec::new()));
        } else if let (Some(change), Some(last)) = (line.strip_prefix("- "), found.last_mut()) {
            last.1.push(change.trim().to_string());
        }
    }
    found
}

fn numbers(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

/// Changes between `seen` and `current`, newest first. A new installation has nothing to
/// announce; one from before this notice existed hears about the running version only.
pub fn whats_new(current: &str, seen: Option<&str>, first_start: bool) -> Option<WhatsNew> {
    whats_new_in(&releases(CHANGELOG), current, seen, first_start)
}

pub fn whats_new_in(
    log: &[(String, Vec<String>)],
    current: &str,
    seen: Option<&str>,
    first_start: bool,
) -> Option<WhatsNew> {
    if seen == Some(current) || (seen.is_none() && first_start) {
        return None;
    }
    let now = numbers(current)?;
    let changes: Vec<String> = log
        .iter()
        .filter(|(v, _)| {
            let Some(v) = numbers(v) else { return false };
            v <= now
                && match seen.and_then(numbers) {
                    None if seen.is_none() => v == now,
                    None => false,
                    Some(s) => v > s,
                }
        })
        .flat_map(|(_, c)| c.clone())
        .collect();
    (!changes.is_empty()).then(|| WhatsNew {
        version: current.to_string(),
        changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announces_what_changed_since_the_last_version_seen() {
        let log = releases("# Changes\n\n## 0.1.4\n- New\n- Better\n\n## 0.1.3\n- Old\n");
        assert_eq!(
            whats_new_in(&log, "0.1.4", Some("0.1.3"), false)
                .unwrap()
                .changes,
            vec!["New", "Better"]
        );
        assert!(whats_new_in(&log, "0.1.4", Some("0.1.4"), false).is_none());
        assert!(
            whats_new_in(&log, "0.1.4", None, true).is_none(),
            "a new installation"
        );
        assert_eq!(
            whats_new_in(&log, "0.1.4", None, false)
                .unwrap()
                .changes
                .len(),
            2
        );
        assert_eq!(
            whats_new_in(&log, "0.1.4", Some("0.1.2"), false)
                .unwrap()
                .changes
                .len(),
            3
        );
    }
}
