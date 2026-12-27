# Using Solander

- [Adding and updating things](#adding-and-updating-things)
- [Backlog](#backlog)
- [Stats](#stats)
- [TV shows](#tv-shows)
- [Importing](#importing)
- [Cover art](#cover-art)
- [Settings](#settings)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Where your data lives](#where-your-data-lives)

## Adding and updating things

Press **Add** (or Ctrl+N), type a title and save. A cover appears a few seconds later, along with the year, the author, director or developer, and a book's page count, if you left them blank. It never changes what you filled in yourself.

Everything has a **status**: planned, in progress, finished, on hold or dropped. Starting something fills in the start date. Finishing it fills in the finish date and completes the progress.

For quick changes, right-click anything in the list: log an episode or an hour, change its status, open it or delete it. In an open item, the − and + buttons next to the progress do the same. Logging a show's last episode marks it finished.

**Read it again?** On a finished item, choose **Read again** next to the finish date (**Watched again** for films and shows, **Played again** for games). Today becomes the latest finish, and the earlier ones are kept under **Before**, where × removes one.

Search looks through titles, people, tags, notes and years. You can also filter by kind and status, sort by most things, and switch between a table, cards and posters. The menu (⋯ at the top right) can put the filters in a sidebar instead, with counts and this year's totals.

## Backlog

**Backlog** (top right, beside the view buttons) shows everything you plan to get to, in a section for each kind. Pick a kind at the top to see just its section, with more detail. The number beside each title is its place in the queue.

- **Anything planned is in its backlog.** New items start as planned and join the end. **+** at the top of a section plans something new.
- **Reorder** by dragging. You can also right-click and choose **Move to top** or **Move to bottom**, or select an item and press Alt+↑ or Alt+↓.
- **Start** (point at an item to see it) marks it in progress from today, which takes it out of the backlog.
- **Search** narrows every section. You can't drag while you're searching.

## Stats

**Stats** (top right) is a year in review: a sentence that sums it up, then

- **On the shelf:** everything you finished, month by month, as a row of book spines coloured by kind. Point at one to see what it was, and click to open it.
- **How you rated them:** how many got each rating, and the average.
- **Favourites:** the best-rated things you finished.

Pick another year at the top right, or **All time**. Rereads and rewatches count each time. Something finished with no date only counts towards all time. The kind tabs and search narrow the stats too.

## TV shows

When a show's cover comes from TVmaze, the show is linked to TVmaze's episode guide (under **Also on** in the item). From then on:

- Its total is the number of episodes out so far, kept up to date as new ones air. Set your own total and it stays yours.
- Under the progress, it says what's up next, when the next episode airs once you're caught up, or how many have come out since you finished.

Only regular episodes count, not specials. If TVmaze can't confidently match a show, it gets no guide: fill in the year, or use **Choose...** to pick the right show's cover.

| Up next in a show | Watched again |
| --- | --- |
| ![Episode guide under a show's progress](screenshots/episodes.png) | ![Earlier watches under Before](screenshots/rewatch.png) |

## Importing

Open the menu (⋯) and choose **Import from Goodreads**, **Import from Letterboxd** or **Sync with Steam**. Before anything changes, you see what will happen: how many items are new, which ones change and how, and what's already up to date.

The import window watches your Downloads folder, so an export shows up there as soon as it has downloaded. Saved it somewhere else? Drag the file onto the window.

| Checking a Goodreads import | Choosing what to add from Steam |
| --- | --- |
| ![Goodreads import preview](screenshots/import.png) | ![Steam sync choices](screenshots/steam.png) |

### Goodreads

1. On goodreads.com, open **My Books**, then **Import and export** (under Tools), and choose **Export Library**. Use a browser on your computer: the phone app can't export.
2. Download the file when it's ready, then click **Import** next to it in Solander.

Your shelves become statuses: read, currently reading and to read, plus custom ones read by name ("dnf" means dropped, "on-hold" means on hold). Other shelves become tags. Ratings, page counts, the date you finished, reviews, private notes, the format and the original publication year come across too, and your to-read order becomes the backlog's. Goodreads doesn't export the page you're on, so books in progress start at page 0.

### Letterboxd

1. On letterboxd.com, open **Settings**, then **Data**, and choose **Export your data**.
2. Save the ZIP, then click **Import** next to it in Solander. There's no need to unzip it.

Watched films come in as finished, with every diary date, and your watchlist as planned, oldest first. Half-star ratings, diary tags and your latest review come across. Letterboxd doesn't export directors, so those are filled in from the cover match.

### Steam

Steam needs a key of your own, and your library has to be visible:

1. Get a key at [steamcommunity.com/dev/apikey](https://steamcommunity.com/dev/apikey). Where it asks for a domain name, enter anything, such as `localhost`.
2. In Steam's privacy settings, set **Game details** to **Public**. Steam won't share your games otherwise, even with your own key.
3. In Solander, choose **Sync with Steam**, paste the key, and enter your profile link, custom URL name or SteamID.

Games you already track get their hours from Steam. Then you choose what to add: games played in the last two weeks (as in progress), others you've played (as on hold), and ones you've never played (to your backlog). Steam can't say whether you finished a game, so that's up to you.

With **Sync each time Solander opens** on, hours keep themselves up to date, and the app only mentions a sync when something changed. The key is kept in Windows Credential Manager. **Remove**, in the Steam window, deletes it.

### Undoing an import

The message after an import has an **Undo** button for 15 seconds. It removes what the import added and puts back what it changed. After that, there are the [daily backups](#where-your-data-lives).

### Importing again

Import a newer export, or sync Steam, whenever you like. Nothing is added twice:

- What you changed on the site since last time comes across, and what you changed in the app stays. If you changed the same thing in both places, the app's version stays.
- Something you had before you imported it is matched by title, and by year and author where both are known. Its blanks are filled in and its status moves forward, never back. Your own rating, notes and dates stay.
- Anything you delete stays deleted when you import again.

## Cover art

| Kind | Where covers come from |
| --- | --- |
| Books | Open Library, then Apple Books |
| Films | Apple |
| TV shows | TVmaze |
| Games | Steam |

A cover is only used when the title matches closely, and the year and creator agree where you've filled them in. When nothing matches well enough, the item keeps its cloth-bound cover instead of getting a wrong one. Filling in the year helps with remakes and shows that share a name.

To change one, open the item. Under its cover:

- **Find again** looks it up again.
- **Choose...** shows up to eight to pick from.
- **Image link...** uses a picture from the web. Right-click one in your browser, choose **Copy image address** and paste it in. It has to start with `https://`.
- **Drop an image file** (JPEG, PNG or WebP) onto the window to use your own.
- **Remove** goes back to the cloth cover.

A cover you picked or removed yourself is never replaced automatically. Otherwise, changing an item's kind, title, creator or year looks its cover up again.

The app spaces its requests out to stay within each service's limits, so a big library takes a while to fill in the first time. The status bar shows how many are left.

## Settings

These are in the menu (⋯):

- **Stay offline** stops the app using the internet for anything: covers, episode guides, Steam and update checks. Links you click still open in your browser.
- **Find covers online** turns automatic lookups on or off. With it off, the buttons on an item still work when you use them, and a show's episode guide is fetched when you open the show.
- **Check for updates** asks GitHub once a day whether there's a newer version. It's only there in versions downloaded from GitHub. Nothing is downloaded or installed without you.
- **Find missing covers now** tries again for everything without a cover. Otherwise the app waits two weeks before retrying something it couldn't find.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+N | Add an item (of the kind you're viewing) |
| Ctrl+F | Search |
| Ctrl+S or Ctrl+Enter | Save the item you're editing |
| Esc | Close the editor |
| ↓ or → | Select the next item (and open it, if an item is open) |
| ↑ or ← | Select the previous item |
| Enter | Open the selected item |
| Alt+↑ or Alt+↓ | Move the selected item up or down its backlog (in the Backlog view) |
| Delete | Delete the selected item (asks first) |

The arrow keys and Enter work when you're not typing in a box. Click a column heading in the table to sort by it, and again to reverse the order.

## Where your data lives

| What | Where |
| --- | --- |
| Your library | `%APPDATA%\Solander\data\library.db` |
| Daily backups of it | `%APPDATA%\Solander\data\backups\` |
| Cover images | `%APPDATA%\Solander\data\covers\` |
| Window size and settings | `%APPDATA%\Solander\data\app.ron` |
| Crash log, if anything goes wrong | `%APPDATA%\Solander\data\crash.log` |
| Steam key, if you connect Steam | Windows Credential Manager, under Generic Credentials |
| CSV exports | Your Documents folder |
| The app, if you used the installer | `%LOCALAPPDATA%\Programs\Solander\` |

(To open one of these, paste it into File Explorer's address bar.)

**Backups.** The first time you open the app each day, it saves a copy of your library, such as `library-2026-12-27.db`, and keeps the last 14. To go back to one, choose **Show backups** in the menu, then close the app. In the folder above it, rename `library.db` to keep it just in case, and put a copy of the backup there, named `library.db`. Backups don't include cover images. The app downloads any that are missing.

**Moving to another PC.** With the app closed, copy `library.db` and the `covers` folder across.

**Using another file.** Set the `SOLANDER_DB` environment variable to its path before starting the app. Its covers and backups are kept beside it.

**From before it was Solander.** Up to version 0.4 the app was called Media Tracker. The first time Solander opens, it moves that library, its covers, backups, settings and Steam key across.
