# Privacy

emails keeps your mail on your computer. There is no emails account and no emails server that sees your mail.

## Every network request the app makes

| Request | When | To whom |
|---|---|---|
| Reading and sending mail | Always, for the accounts you add | Your own mail servers (IMAP and SMTP) |
| Google sign-in | Only if you choose "Sign in with Google", and once more when you remove that account, to cancel its access | Google |
| Microsoft sign-in | Only if you add an Outlook account, and about once an hour while it is in use, to renew its access | Microsoft |
| Remote images in a message | Only when you click "Show images", for senders you chose to always allow, or for every message if you turn on "Load pictures from the internet" in Settings | The server named in the message |
| Logos of senders' domains | Only if you turn on "Download logos of senders' domains" in Settings → Privacy; then once every three months for each domain of a confirmed sender | [favicons.page](https://favicons.page) and, when it has none, [favicon.vemetric.com](https://favicon.vemetric.com). They receive the domain only (such as `example.com`), never an address, a name or a message. Personal mail providers are not asked about |
| Unsubscribe | Only when you confirm "Unsubscribe" on a mailing | The sender's unsubscribe address |
| Opening a link | When you click one | Your browser opens it |

Nothing else. No analytics library, no crash reporter, no usage count and no check for new versions: the app never contacts the project.

## Google user data

This section describes how the emails app accesses, uses, stores and shares Google user data when you add a Gmail account with "Sign in with Google". emails is a mail program that runs on your own computer. It is an open-source project, maintained on GitHub, and its source code is public at [github.com/antoniopicone/emails](https://github.com/antoniopicone/emails).

### What Google user data emails accesses

With your permission, emails asks Google for the Gmail scope `https://mail.google.com/`. Through it the app accesses:

- your Gmail messages: senders, recipients, subjects, dates, text and attachments
- your Gmail folders and labels, and whether a message is read, starred, a draft or deleted
- your Gmail address, which you type in yourself

It accesses nothing else in your Google account: not your contacts, calendar, files, photos or profile.

### How emails uses Google user data

emails uses this data only to work as your mail program:

- to download your mail to your computer and show it to you
- to search your mail, on your computer
- to send the messages you write, and to save your drafts
- to apply the changes you make: mark as read, star, move, archive, delete
- to protect you while you read: removing tracking pixels, warning about suspected phishing, and showing whether a sender was confirmed

All of this happens on your computer. emails does not use Google user data for advertising, for profiling, for market research or for any purpose other than these features.

### How Google user data is shared, transferred or disclosed

emails does not share, transfer, sell or disclose Google user data to anyone, with one exception that is off unless you switch it on: with "Download logos of senders' domains" turned on, the domain names of confirmed senders (never addresses, names or message content) are sent to favicons.page and favicon.vemetric.com to fetch their logos.

- Your mail travels directly between Google's servers and your computer. There is no emails server in between, and the developer of emails has no access to your mail, your address or your sign-in.
- Data leaves your computer only when you ask for it yourself: when you send a message, it goes to Google's mail server for delivery; when you click "Show images" (or have chosen to load pictures automatically), your computer loads the pictures from the servers the message names; when you confirm "Unsubscribe", a request goes to the mailing's sender; if you turned on the downloading of logos, senders' domain names go to the two icon services named above.
- No person other than you reads your mail.

### How Google user data is stored and protected

- Your mail is stored only on your computer, in a database encrypted with SQLCipher (AES-256). The key of that database is kept in your system's password store (the Secret Service keyring on Linux, the Keychain on macOS, the Credential Manager on Windows).
- The sign-in token that Google gives emails is kept in the same system password store, never in emails's own files.
- Connections to Google use TLS encryption. emails never sees your Google password: you enter it in your browser, on Google's own page.
- Attachments you open are written to a temporary folder readable by you only, which is emptied after 30 minutes and when emails quits.

### How long Google user data is kept, and how to delete it

- Your mail stays in the database on your computer for as long as the account is added to emails, so that you can read and search it without a connection.
- To delete it, remove the account in Settings → Accounts. This deletes the local copy of the account's mail and its sign-in token from your computer, and asks Google to cancel the token so that it stops working.
- You can also withdraw emails's access at any time in your Google account, under [Third-party apps and services](https://myaccount.google.com/connections).
- Before you uninstall emails, remove your accounts in Settings → Accounts, so that their sign-in tokens are deleted and cancelled as described above.
- Uninstalling emails and deleting its data folder removes the mail it stored. On Linux the folder is `~/.local/share/io.github.antoniopicone.emails/`. The sign-in tokens of accounts you did not remove, and the key of the database, are not in that folder: they stay in your system's password store under the name "emails". Delete those entries there (Passwords and Keys on Linux, Keychain Access on macOS, Credential Manager on Windows), or withdraw emails's access in your Google account as described above.
- Because the developer never receives your data, there is nothing held elsewhere to delete. For questions about your data, open an issue at [github.com/antoniopicone/emails/issues](https://github.com/antoniopicone/emails/issues).

### Limited Use

emails's use and transfer of information received from Google APIs to any other app adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

emails does not use Google user data, or data obtained through Google Workspace APIs, to develop, improve or train artificial intelligence or machine learning models, and does not transfer it to anyone for that purpose.

### Changes

If the way emails uses Google user data changes, this page is updated first, and the app asks for your consent again before using the data in a new way. Last updated: 3 December 2026.

## Microsoft account data

When you add an Outlook account, you sign in with Microsoft in your browser and emails receives access to your Outlook mail over IMAP and SMTP. It is handled in the same way as described above for Google: the mail goes directly between Microsoft's servers and your computer, it is stored only in the encrypted database on your computer, the sign-in token is kept in your system's password store, and nothing is shared with anyone or used for advertising or for training AI models. Removing the account in emails deletes its mail and token from your computer. You can withdraw access in your Microsoft account, under apps and services with access.

## Never collected

Email addresses, names, subjects, mail text, attachments, contacts, folder names, mail server names, IP addresses. (A service you ask a logo from sees your IP address, as any website does; the emails project receives nothing.)

## Where your data lives

- Mail, search index, drafts, settings: an encrypted database in `~/.local/share/io.github.antoniopicone.emails/`.
- Passwords, Google and Microsoft tokens and the database key: the system keyring.
- Attachments you open: a temporary folder, emptied after 30 minutes and when emails quits.

Removing an account in Settings deletes its local mail and its saved password. Nothing changes on the server.
