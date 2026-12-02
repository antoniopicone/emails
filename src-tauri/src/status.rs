//! The unread count for status bars outside the app.
//!
//! While emails runs it keeps `$XDG_RUNTIME_DIR/emails/status.json` up to date:
//!
//! ```json
//! { "unread": 3, "open": "/usr/bin/emails", "pid": 4242 }
//! ```
//!
//! `unread` counts the unread messages in every account's inbox; `open` is the program
//! to start to show the window (a second start only brings the running one forward);
//! `pid` is the running app. The file is removed when the app quits, also when it is told
//! to stop by a signal; after a crash it stays behind, so a bar should hide its item when
//! `pid` is no longer an emails process. The runtime
//! folder belongs to the user alone and is emptied at logout.

use std::path::{Path, PathBuf};

/// `$XDG_RUNTIME_DIR/emails/status.json`, or None where there is no runtime folder.
pub fn path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    let runtime = PathBuf::from(runtime);
    // Only an absolute folder: a relative one would land wherever the app was started.
    runtime.is_absolute().then(|| runtime.join("emails").join("status.json"))
}

/// The file's text for this many unread messages.
pub fn contents(unread: i64, program: &Path) -> String {
    serde_json::json!({ "unread": unread.max(0), "open": program, "pid": std::process::id() }).to_string() + "\n"
}

/// Write the file whole, so a reader never sees half of it.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    create_private_dir(dir)?;
    let temporary = dir.join(".status.json.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

pub fn remove() {
    if let Some(path) = path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_written_whole_and_reads_as_json() {
        let dir = std::env::temp_dir().join(format!("emails-status-{}", std::process::id()));
        let file = dir.join("emails").join("status.json");
        write(&file, &contents(7, Path::new("/usr/bin/emails"))).unwrap();
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(value["unread"], 7);
        assert_eq!(value["open"], "/usr/bin/emails");
        assert_eq!(value["pid"], std::process::id());
        assert!(contents(-1, Path::new("x")).contains("\"unread\":0"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
