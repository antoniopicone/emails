# emails

A modern, fast, privacy-first email client that keeps your mail on your computer.
Free and open source, for Linux, Windows and macOS.
It is built entirely in **Rust**: the engine (sync, search, encryption) and the
interface (Leptos, compiled to WebAssembly), which makes it small and fast: a 14 MB download that starts in
about half a second.

Gmail, Outlook and any IMAP account, one inbox for all of them, search that reaches back
years, and protection against trackers and phishing built in.

## Why emails

- **Free.** No price, no account with us, no ads.
- **Open source.** Apache-2.0. Every line is public: read it, build it, fork it.
- **Private.** Mail is stored encrypted on your computer. Trackers are removed
  and suspicious mail is flagged before you click.

## Install

emails runs on Linux, Windows and macOS. Packages, when a release exists, are on the
[releases page](https://github.com/antoniopicone/emails/releases).

### Build from source

On Linux you need Rust from [rustup](https://rustup.rs) with the WebAssembly target, Trunk, the Tauri command line, and Tauri's Linux libraries:

```bash
sudo apt install -y rustc cargo libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev libxdo-dev pkg-config
```

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked trunk tauri-cli
```

```bash
cargo tauri build --bundles deb
```

The package lands in `src-tauri/target/release/bundle/deb/`. To add the app to
your menu without installing the package, run `sh scripts/install-launcher.sh`.

## Uninstall

Removing the package takes away the program, its menu entry and its icons:

```bash
sudo apt remove emails
```

```bash
sudo dnf remove emails
```

Like other Linux apps, this leaves your own data in place, so that a reinstall
finds your accounts and mail again. To remove everything, quit emails first
(tray icon → Quit), then delete these three things.

| What | Where | Remove it with |
| --- | --- | --- |
| Downloaded mail, search index, drafts and settings (the encrypted database) | `~/.local/share/io.github.antoniopicone.emails/` | `rm -rf ~/.local/share/io.github.antoniopicone.emails` |
| The start-at-login entry | `~/.config/autostart/emails.desktop` | `rm -f ~/.config/autostart/emails.desktop` |
| Account passwords and the database key | The system keyring, under the name "emails" | `secret-tool clear service emails` |

`secret-tool` is in the package `libsecret-tools` (Debian, Ubuntu) or
`libsecret` (Fedora). Without it, open "Passwords and Keys", search for
"emails" and delete the entries.

This deletes only the copy on this computer: your mail stays on your mail
servers. The database cannot be read without the key from the keyring, so once
the keyring entries are gone a leftover database file is unreadable anyway.

If you ran `scripts/install-launcher.sh` from a source checkout, undo it with
`sh scripts/install-launcher.sh remove`.

## Adding your mail

- **Gmail:** choose Google, then follow the three steps to create an app
  password in your Google account (it needs 2-step verification). A build that
  carries a Google client ID can also sign in with Google in the browser.
- **iCloud:** choose iCloud and use an app-specific password.
- **Outlook, Hotmail, Live and Microsoft 365:** choose Outlook and sign in with
  Microsoft in your browser. Microsoft accepts no password for mail.
- **Any other account:** enter your address and password; the server names are
  guessed from the address and can be corrected.

Passwords are stored in the system keyring, never in the app's files.

## Features

**All your accounts, one inbox**

Gmail and any IMAP account side by side. "All inboxes" shows every account's mail together; star the folders you use most to keep them at the top.

**Search that reaches back years**

Every message is indexed on your computer, however old. Narrow by account, attachment or date, or type `from:`, `subject:`, `has:attachment`, `before:2024-01-31`. Text that is not downloaded yet can be searched on the server.

**Warns you before you click**

A message is flagged when your mail server could not confirm the sender, when the name claims to be a company the address does not belong to, when a link shows one site but leads to another, or when an address imitates a known one with look-alike letters. One click blocks the sender.

**Removes trackers, offers unsubscribe**

Hidden images that report when you open a message are removed, and tracking codes are stripped from links. Pictures from the internet load only when you ask. Mailings get an Unsubscribe button that sends the request for you.

**Write with less friction**

Rich text, signatures (with a picture if you like), attachments, send later, and a few seconds to undo a send. Drafts are saved as you type and kept on the server. A quick reply box sits under every message.

**Keep on top of it**

Archive, delete and snooze are one click. Move by menu or by dragging onto a folder, mark with colours, pin, flag, set rules for new mail, and undo any of it.

**Private, and you can check**

Mail is stored in an encrypted database; passwords stay in the system keyring. Every protection has a switch, and the app never contacts the project: no usage count, no update check.

**Set up in a minute**

A short welcome adds your first account and lets you pick the theme, text size and time format. Light and dark themes, three fonts, and a tray icon that keeps new-mail notifications coming.



## Privacy

emails has no server of its own that sees your mail. It talks to your mail
servers, and to nobody else unless you ask (showing remote images, signing in
with Google, unsubscribing).

Nothing goes to the project itself: there is no usage count and no check for
new versions.

Every request the app makes is listed in [PRIVACY.md](PRIVACY.md).

## Built with

| Part | What it does | Why |
| --- | --- | --- |
| **Rust** | The engine: sync, parsing, search, sending, encryption | Memory-safe and fast, with no pauses for garbage collection |
| **Tauri 2** | The window, using the system's WebKitGTK | No bundled browser engine, so the download is about 14 MB |
| **SQLite + SQLCipher + FTS5** | Local storage, encrypted, with full-text search | One file, no database server, search that stays quick on large mailboxes |
| **tokio, async-imap, lettre, mail-parser, ammonia, rustls, keyring** | Mail protocols, parsing, HTML cleaning, TLS, credentials | Small, focused Rust libraries |
| **Leptos, WebAssembly, Trunk** | The interface, in Rust, with fine-grained updates | One language end to end, typed calls to the engine, no JavaScript dependencies |

## How it works

The interface never touches the network or the database. It calls commands in
the Rust engine and listens for events; everything it shows is read from the
local database, which is why lists and messages appear at once.

For each account a background task keeps that database in step with the server:

1. Send the changes you made (moves, flags, drafts), queued if you were offline.
2. Fetch the folder list, then every folder's headers and flags, inbox first.
3. Download the text of the newest messages straight away, the rest in the background.
4. Wait for the server to announce new mail (IMAP IDLE), which arrives within a second or two.

Mail HTML is sanitised in Rust, then shown in a sandboxed frame with scripts off
and network access blocked until you choose "Show images".

```
ui/src/              interface (Rust, Leptos, compiled to WebAssembly)
  api.rs tauri.rs    the only place that calls the engine
  store.rs           the state of the interface
  *_pane.rs, composer.rs, settings.rs, …   the screens
ui/locales/          translations (it.json), one file per language
src-tauri/src/       engine (Rust)
  lib.rs             commands the interface calls, background tasks
  sync.rs imap.rs    keeping the local database in step with the server
  db.rs              all the SQL
  parse.rs           reading and cleaning mail
  smtp.rs oauth.rs   sending, Google and Microsoft sign-in
```

## Tests

```bash
cargo test --manifest-path ui/Cargo.toml
```

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

The end-to-end tests run against a local Dovecot mail server (needs Docker):

```bash
sh tests/mail-server.sh
```

```bash
EMAILS_TEST_IMAP=127.0.0.1:3143 EMAILS_TEST_SMTP=127.0.0.1:3025 cargo test --manifest-path src-tauri/Cargo.toml
```

## Known limits

- Windows and macOS are newer than Linux and less tested: Windows was tried on
  Windows 11, macOS on an Intel Mac only. Their installers are not signed with
  a certificate yet, so both systems warn on first start.
- iCloud Mail signs in with an app-specific password from the Apple Account;
  Apple offers no other way for mail apps that are not its own.
- Gmail signs in with Google in the browser when the build carries a Google
  client ID, or else with an app password. Until Google has verified the app for
  the restricted Gmail scope, its consent screen warns that the app is
  unverified and only test users listed in the Google Cloud project can sign in.
- Outlook sign-in is new. A work or school account may answer "needs admin
  approval": the organisation's administrator has to allow emails once, or you
  build the app with a client ID from your own organisation. Some
  organisations switch off sending over SMTP, which emails uses.
- Categories, pins and snoozes are stored on this computer, not on the server.
- Server-side search understands plain ASCII words only.
- HTML mail is always shown on a white background, also in the dark theme.
- Blocking a sender moves their mail when emails syncs, so it only works while the app runs.
- No Flatpak yet.

## Licence

[Apache-2.0](LICENSE). Attribution is in [NOTICE](NOTICE). Third-party components are listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
