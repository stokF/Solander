# Security

Solander is a single-user app. Your library is a file on your own computer, and there's no server, account or login behind it. This page says what the app does to keep that library private and in one piece, what it leaves to Windows, and how to report a problem.

## Reporting a problem

Please don't open a public issue for something that could put people's data at risk. Use **Security > Report a vulnerability** on this repository instead, which only the maintainer can see. Say what you did, what happened and which version you have (it's at the bottom of the ⋯ menu).

Fixes go into the newest version. Older ones aren't updated.

## What it protects against

There's little for an attacker to reach: the app listens for no connections and runs nobody else's code. What's left is what it reads and who can read its files. Most of the protections below have a test that fails if they're taken away.

| Risk | What the app does |
|---|---|
| A tampered export, picture or website reply | Sizes, text and numbers are limited as they're read. A ZIP can't unpack to more than 100 MB. `src/hostile_input.rs` feeds thousands of damaged files through every reader. |
| A library file from somebody else | Triggers and views inside it never run, the file is checked for damage each time it opens, and cover names can't point outside the covers folder. |
| Text you deleted being recovered | Deleting an item wipes its text from the library file. (Backups still hold it until they expire, up to 14 days of use later.) |
| Somebody on the network | Every connection uses HTTPS, redirects included. Pictures are only fetched from the four services that provide them, or from a link you paste. |
| Your Steam key leaking | It's kept in Windows Credential Manager. It's sent only to Steam, in a request header so that it stays out of addresses, and never follows a redirect or shows up in a message. (If Steam turns the header down, the app tries once with the key as a parameter, which is Steam's usual way.) |
| A link that starts a program | Only secure pages on the seven sites the app knows can be opened, checked in `src/links.rs`. |
| A program or DLL planted beside the app | Windows' own DLLs load from the Windows folder only, and Windows' own programs (File Explorer and Notepad) are started by their full paths. |
| A title that a spreadsheet would run as a formula | The CSV export puts an apostrophe in front of text that starts like one. |
| A vulnerable dependency | GitHub checks them all against the RustSec list, whenever they change and once a week. |
| A tampered download | Releases are built by GitHub from this repository, and come with checksums and a signed build record. See below. |

The app is written in Rust, which rules out most memory errors. Its library is compiled with `unsafe` code forbidden. The one exception in the whole project is a single call to Windows in `src/main.rs`.

## What goes over the internet

Turn on **Stay offline** in the ⋯ menu and nothing does. Otherwise:

| When | Where | What's sent |
|---|---|---|
| Finding covers and details | Open Library, Apple, TVmaze or Steam, depending on the kind | The title, plus the author for books, or an ISBN or Steam app id from an import |
| Episode guides | TVmaze | The show's TVmaze number |
| Using a picture from a link you paste | The site it's on | Only the request for that picture |
| Syncing Steam, once you've connected it | Steam | Your key and profile |
| Checking for updates, once a day | GitHub | Nothing about you or your library |

As with any website, each one sees your IP address. No ratings, notes, dates or anything else in your library are ever sent, and there are no analytics or crash reports. If the app crashes, it writes `crash.log` in its own data folder, and that's as far as it goes.

## What it leaves to Windows

- **Encryption.** The library isn't encrypted by the app, so anybody who can sign in to your Windows account can read it. So could somebody holding the computer's drive, unless Windows encrypts it: turn on Device encryption or BitLocker in Windows' settings.
- **Other programs.** Anything running under your account can read your files, this app's included. No ordinary desktop app can prevent that.
- **Signing.** Releases aren't signed with a paid certificate, so SmartScreen warns about them the first time, and Smart App Control, where it's on, blocks them.

## Checking a download

Each release lists the SHA-256 checksum of every file. In PowerShell:

```powershell
Get-FileHash .\solander-setup-0.5.0.exe
```

For proof that GitHub built the file from this repository, use the [GitHub CLI](https://cli.github.com) (public repositories only):

```powershell
gh attestation verify .\solander-setup-0.5.0.exe --repo OWNER/solander
```

## How this was checked

Version 0.5.0 was reviewed against the [OWASP Desktop App Security Top 10](https://owasp.org/projects/desktop-app-security-top-10), a list of the most common weaknesses in desktop apps.

| | OWASP category | Here |
|---|---|---|
| DA1 | Injections | SQL always takes values as parameters. Links, CSV cells, file names and planted DLLs are covered above. |
| DA2 | Broken authentication and session management | Doesn't apply: no accounts, logins or sessions. |
| DA3 | Sensitive data exposure | The Steam key is in Credential Manager, deleted text is wiped, and nothing is logged but crashes. |
| DA4 | Improper cryptography usage | The app has none of its own. HTTPS uses rustls, with TLS 1.2 and 1.3 only. |
| DA5 | Improper authorization | One user, in their own profile. It installs and runs without administrator rights. |
| DA6 | Security misconfiguration | Files are recognised by what's in them as well as by name, and each protection is on by default. |
| DA7 | Insecure communication | HTTPS only, with certificates always checked. |
| DA8 | Poor code quality | `unsafe` is forbidden, tests cover the protections above, and `tests/windows_exe.rs` checks the finished `.exe` for Windows' own (address randomisation, no running of data, Control Flow Guard). Not done: code signing. |
| DA9 | Using components with known vulnerabilities | Checked weekly, with updates suggested by Dependabot. |
| DA10 | Insufficient logging and monitoring | A crash log on your computer only. There's no server to monitor. |

This was the project's own review, not an independent audit.
