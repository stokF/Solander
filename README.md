# Solander

A private library for the books, films, TV shows and games you're into. It's a Windows desktop app written in Rust: no account, no ads, no tracking, and everything you add stays in a file on your own PC.

![The table view](docs/screenshots/table.png)

A *solander* is the lidded, cloth-covered box that museums and libraries keep precious books, prints and manuscripts in. It's named after Daniel Solander, who catalogued the British Museum's collection.

## What it does

- **Tracks four kinds of media** with the right details for each: pages, episodes or hours, half-star ratings, tags, dates and notes, and every reread and rewatch.
- **Finds covers and fills in blanks** such as the year, author or director. You can always choose another cover or add your own.
- **Keeps a backlog for each kind**, in the order you want to get to it. Drag to reorder.
- **Follows TV shows:** what's up next, when the next episode airs, and how many you're behind.
- **Sums up your year:** what you finished month by month, how you rated it, and your favourites.
- **Brings in your history** from Goodreads and Letterboxd exports, and keeps your Steam hours up to date. You see what will change first, and can undo it.
- **Backs itself up** every day you use it, and exports to a spreadsheet.

| Cards, with an item open | Poster wall with sidebar |
| --- | --- |
| ![Cards view with the detail panel](docs/screenshots/cards.png) | ![Posters and sidebar](docs/screenshots/posters-sidebar.png) |
| **Backlog** | **Stats** |
| ![Backlog](docs/screenshots/backlog.png) | ![Stats](docs/screenshots/stats.png) |

(The covers in these pictures are generated stand-ins. The cloth-bound ones are what the app shows when it has no art for something.)

## Install it

You need Windows 10 or 11, 64-bit.

1. Download `solander-setup-0.5.0.exe` (or whichever version is newest) from [the latest release](../../releases/latest).
2. Run it. It installs for you alone, so it doesn't ask for administrator rights.
3. The download isn't signed with a paid certificate, so Windows may say it "protected your PC". Choose **More info**, then **Run anyway**. [Check the download first](SECURITY.md#checking-a-download) if you'd like to be sure of it.

If it says **Smart App Control** blocked it instead, there's no "Run anyway": that Windows 11 feature stops unsigned apps it doesn't recognise, and Microsoft [has no exception for single apps](https://support.microsoft.com/en-us/topic/what-is-smart-app-control-285ea03d-fa88-4d56-882e-6698afdb7003). You'd have to turn it off in Windows Security, under **App & browser control**.

There's also `solander.exe` on its own, for running without installing. Give it a folder of its own rather than running it from Downloads.

Solander tells you when there's a new version. To update, download the new installer and run it: your library stays as it is. To remove the app, use **Settings > Apps** in Windows. Your library is left behind in case you come back.

The [guide](docs/guide.md) covers everything else, from importing to keyboard shortcuts.

## Privacy and security

- **It works offline.** Turn on **Stay offline** in the ⋯ menu and it never uses the internet at all.
- **Otherwise, it only goes online to** look up covers and episode guides (sending the title, plus the author for books), read your Steam library if you connect it, and ask GitHub once a day whether there's a new version.
- **There's no account** because there's nothing to sign in to. No ratings, notes or dates ever leave your PC, and there are no analytics.
- **Your library is as private as your Windows account.** The app doesn't encrypt it, so turn on Device encryption or BitLocker if somebody else could get hold of the computer.

[SECURITY.md](SECURITY.md) has the details: what it protects against and how, how it was checked against OWASP's list for desktop apps, and how to report a problem.

## Build it yourself

1. Install Rust 1.95 or newer from <https://rustup.rs>. If it says the Visual Studio C++ build tools are missing, let it install them.
2. In this folder, run:

   ```powershell
   cargo run --release
   ```

The first build takes a few minutes. The app is then at `target\release\solander.exe`. To look around with sample data and without touching your own library, run `cargo run --example demo`.

If you fork this repository, GitHub can build it for you: every push makes an `.exe` and an installer, under **Actions**. [docs/developing.md](docs/developing.md) explains that, making releases, and where everything is in the code.

## Credits

Covers and details come from [Open Library](https://openlibrary.org), Apple, [TVmaze](https://www.tvmaze.com) and Steam. TVmaze's data and images are licensed [CC BY-SA](https://creativecommons.org/licenses/by-sa/4.0/). Covers belong to their publishers and studios; the app keeps them for your own use only.

Built with [egui](https://github.com/emilk/egui) and [SQLite](https://sqlite.org). Type is set in [Literata](https://github.com/googlefonts/literata) and [Hanken Grotesk](https://github.com/marcologous/hanken-grotesk) (SIL Open Font License), with icons from [Phosphor](https://phosphoricons.com) (MIT). Solander isn't connected with Goodreads, Letterboxd, Steam or any of the others.
