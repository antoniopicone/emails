//! SQLite storage: opening the encrypted database and applying migrations.
//!
//! The file is encrypted with SQLCipher. Its key is 32 random bytes (64 hex
//! digits) that the app keeps in the system keyring, never on disk.

use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, Result};

/// Migrations in order. The database's `user_version` is the number applied.
/// Never edit a released migration; append a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_initial.sql"),
    include_str!("../migrations/0002_send_ops_threads.sql"),
    include_str!("../migrations/0003_recipient_addresses.sql"),
    include_str!("../migrations/0004_drafts_no_pop3.sql"),
    include_str!("../migrations/0005_privacy_drafts_signatures.sql"),
    include_str!("../migrations/0006_trusted_checks_picked_files.sql"),
    include_str!("../migrations/0007_fast_folder_lists.sql"),
    include_str!("../migrations/0008_stricter_sender_checks.sql"),
    include_str!("../migrations/0009_picked_files_time.sql"),
    include_str!("../migrations/0010_signature_html.sql"),
    include_str!("../migrations/0011_attachments_with_content_id.sql"),
    include_str!("../migrations/0012_account_label.sql"),
    include_str!("../migrations/0013_logos.sql"),
];

const PLAIN_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// True when the file is an ordinary, unencrypted SQLite database.
pub fn is_plain(path: &Path) -> bool {
    let mut start = [0u8; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && &start == PLAIN_HEADER
}

fn key_literal(key: &str) -> Result<String> {
    if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("\"x'{key}'\""))
    } else {
        Err(rusqlite::Error::InvalidParameterName("the database key must be 64 hex digits".into()))
    }
}

/// Open the encrypted database, creating it if needed. A database left
/// unencrypted by an earlier version is encrypted in place first.
pub fn open(path: &Path, key: &str) -> Result<Connection> {
    if is_plain(path) {
        encrypt_plain_file(path, key)?;
    }
    let mut conn = Connection::open(path)?;
    conn.execute_batch(&format!("PRAGMA key = {};", key_literal(key)?))?;
    // A wrong key only shows when the file is first read.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    configure(&mut conn)?;
    Ok(conn)
}

/// Copy an unencrypted database into an encrypted one and put it in its place.
fn encrypt_plain_file(path: &Path, key: &str) -> Result<()> {
    let sibling = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        std::path::PathBuf::from(name)
    };
    let encrypted = sibling(".encrypting");
    let _ = std::fs::remove_file(&encrypted);
    {
        let conn = Connection::open(path)?;
        let version = schema_version(&conn)?;
        // Fold the write-ahead log into the main file so nothing is left behind.
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        conn.execute(&format!("ATTACH DATABASE ?1 AS encrypted KEY {}", key_literal(key)?), [encrypted.to_string_lossy()])?;
        conn.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
        conn.execute_batch(&format!("PRAGMA encrypted.user_version = {version}; DETACH DATABASE encrypted;"))?;
    }
    // The old write-ahead files must not be applied to the new database.
    let _ = std::fs::remove_file(sibling("-wal"));
    let _ = std::fs::remove_file(sibling("-shm"));
    std::fs::rename(&encrypted, path).map_err(|e| rusqlite::Error::InvalidPath(format!("{}: {e}", path.display()).into()))?;
    Ok(())
}

/// A fresh in-memory database with the full schema, for tests.
pub fn open_in_memory() -> Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure(&mut conn)?;
    Ok(conn)
}

fn configure(conn: &mut Connection) -> Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    tune(conn)?;
    migrate(conn)
}

/// Settings that make the database faster without making it less safe:
/// - `synchronous = NORMAL` is the recommended level with a write-ahead log: a crash of
///   the app loses nothing, a power cut may lose the last moments, never the file.
/// - temporary tables and sort files stay in memory, so nothing is written unencrypted.
/// - a larger page cache (16 MB) saves decrypting the same pages again and again.
fn tune(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -16_000)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

/// A second, read-only connection to the database `open` prepared, for the interface.
/// With the write-ahead log, reading never waits for the background sync's writes,
/// so lists and searches stay quick while mail is downloading. Call after `open`.
pub fn open_reader(path: &Path, key: &str) -> Result<Connection> {
    use rusqlite::OpenFlags;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.execute_batch(&format!("PRAGMA key = {};", key_literal(key)?))?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
    conn.pragma_update(None, "query_only", "ON")?;
    tune(&conn)?;
    Ok(conn)
}

pub fn schema_version(conn: &Connection) -> Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let applied = schema_version(conn)? as usize;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        open_in_memory().unwrap()
    }

    #[test]
    fn migrations_apply_and_set_version() {
        let conn = memory();
        assert_eq!(schema_version(&conn).unwrap(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let mut conn = memory();
        migrate(&mut conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn full_text_search_finds_old_mail() {
        let conn = memory();
        conn.execute_batch(
            "INSERT INTO accounts (id, address, kind) VALUES (1, 'katy@work.com', 'imap');
             INSERT INTO messages (id, account_id, from_name, from_address, subject, date)
               VALUES (1, 1, 'Nordic Print', 'billing@nordicprint.example', 'Invoice 2023-1102', 1698915720);
             INSERT INTO search_index (rowid, subject, sender, recipients, body)
               VALUES (1, 'Invoice 2023-1102', 'Nordic Print', 'katy@work.com', 'Attached is your invoice.');",
        )
        .unwrap();
        let id: i64 = conn
            .query_row(
                "SELECT m.id FROM search_index s JOIN messages m ON m.id = s.rowid
                 WHERE search_index MATCH 'invoice' AND m.date < 1731000000",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn mail_with_hidden_files_is_downloaded_again() {
        // What version 0.1.12 left: a PDF hidden because it has a Content-ID, next to a message without one.
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..10] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 10).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, address, kind) VALUES (1, 'katy@work.com', 'imap');
             INSERT INTO messages (id, account_id, subject, date) VALUES (1, 1, 'Report', 1), (2, 1, 'Notes', 2);
             INSERT INTO bodies (message_id, html, plain) VALUES (1, NULL, 'See attached.'), (2, NULL, 'Notes.');
             INSERT INTO attachments (message_id, name, content_id) VALUES (1, 'report.pdf', '<f_report>'), (1, 'data.csv', NULL), (2, 'notes.txt', NULL);",
        )
        .unwrap();
        // Two forwards saved as drafts: one of the message whose files are counted anew, one of the other.
        let forward = |id: i64| format!(r#"{{"subject":"Fw","html":"<p>See below.</p>","forwarded":{{"messageId":{id},"items":[{{"index":0,"name":"file","size":1}}]}}}}"#);
        conn.execute("INSERT INTO drafts (id, account_id, content, updated_at) VALUES (1, 1, ?1, 0), (2, 1, ?2, 0)", [forward(1), forward(2)]).unwrap();
        migrate(&mut conn).unwrap();
        let draft = |id: i64| conn.query_row("SELECT content FROM drafts WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(draft(1), r#"{"subject":"Fw","html":"<p>See below.</p>"}"#, "its files are dropped so that no other file is sent in their place");
        assert_eq!(draft(2), forward(2));
        let bodies: Vec<i64> = conn.prepare("SELECT message_id FROM bodies").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(bodies, [2], "the message with a hidden file has no body, so it is fetched again");
        let files: Vec<String> = conn.prepare("SELECT name FROM attachments").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(files, ["notes.txt"]);
    }

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn temp_db(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("emails-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn the_reader_sees_new_mail_and_cannot_change_anything() {
        let path = temp_db("reader");
        let writer = open(&path, KEY).unwrap();
        let reader = open_reader(&path, KEY).unwrap();
        writer.execute("INSERT INTO settings (key, value) VALUES ('theme', 'dark')", []).unwrap();
        let theme: String = reader.query_row("SELECT value FROM settings WHERE key = 'theme'", [], |r| r.get(0)).unwrap();
        assert_eq!(theme, "dark");
        assert!(reader.execute("DELETE FROM settings", []).is_err());
        assert!(open_reader(&path, &"0".repeat(64)).is_err(), "the wrong key opens nothing");
        drop((reader, writer));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn new_database_is_encrypted_and_needs_its_key() {
        let path = temp_db("new");
        open(&path, KEY).unwrap().execute("INSERT INTO settings (key, value) VALUES ('secret', 'hello')", []).unwrap();
        assert!(!is_plain(&path));
        assert!(!std::fs::read(&path).unwrap().windows(5).any(|w| w == b"hello"));
        assert!(open(&path, &KEY.replace('0', "1")).is_err());
        let value: String = open(&path, KEY).unwrap().query_row("SELECT value FROM settings WHERE key = 'secret'", [], |r| r.get(0)).unwrap();
        assert_eq!(value, "hello");
        assert!(open(&path, "short").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn plain_database_is_encrypted_in_place_and_keeps_its_mail() {
        let path = temp_db("plain");
        {
            // What version 0.1.0 left on disk: an unencrypted database, part way through the migrations.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute_batch(
                "INSERT INTO accounts (id, address, kind) VALUES (1, 'katy@work.com', 'imap');
                 INSERT INTO messages (id, account_id, subject, date) VALUES (1, 1, 'Invoice 2023-1102', 1698915720);
                 INSERT INTO search_index (rowid, subject, sender, recipients, body) VALUES (1, 'Invoice 2023-1102', 'Nordic Print', '', 'Attached is your invoice.');",
            )
            .unwrap();
        }
        assert!(is_plain(&path));
        let conn = open(&path, KEY).unwrap();
        assert!(!is_plain(&path));
        assert_eq!(schema_version(&conn).unwrap(), MIGRATIONS.len() as i64);
        let found: i64 = conn.query_row("SELECT rowid FROM search_index WHERE search_index MATCH 'invoice'", [], |r| r.get(0)).unwrap();
        assert_eq!(found, 1);
        drop(conn);
        assert!(!std::fs::read(&path).unwrap().windows(7).any(|w| w == b"Invoice"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn deleting_an_account_removes_its_mail() {
        let conn = memory();
        conn.execute_batch(
            "INSERT INTO accounts (id, address, kind) VALUES (1, 'a@b.c', 'imap');
             INSERT INTO messages (id, account_id, subject, date) VALUES (1, 1, 'x', 0);
             DELETE FROM accounts WHERE id = 1;",
        )
        .unwrap();
        let left: i64 = conn.query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}
