//! What an import means for the library, worked out before anything is written.
//!
//! Each record is matched to an item: the one it's linked to from an earlier
//! import, else one with the same title (and a compatible year and author),
//! else it's new. For a linked item, each value is compared three ways, with
//! what the site says now ("theirs"), what the last import brought in (the
//! "base") and what the library has ("ours"):
//!
//! - changed on the site only: the site's value comes across;
//! - changed in the app only, or in both places: the app's value stays.
//!
//! An item matched by title for the first time only has its blanks filled
//! in, and its status moved along (planned to finished, say), never back.

use std::collections::{HashMap, HashSet};

use jiff::{civil::Date, tz::TimeZone};

use super::{Batch, Fields, Link, Record, Source, text};
use crate::model::{Item, MediaKind, Status, format_rating};

// Plans only live while you look at them, so the size of an update doesn't matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A new item for the library.
    Add(Item),
    /// New values for an item you have.
    Update { before: Item, after: Item },
    /// Already up to date. The link is still recorded or refreshed.
    Same(i64),
    /// You deleted it from the library, so it stays out.
    Deleted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub ext_id: String,
    pub change: Change,
    /// What the site says now, kept with the link for next time.
    pub snapshot: Fields,
    pub hint: Option<String>,
}

impl Step {
    pub fn title(&self) -> &str {
        match &self.change {
            Change::Add(item) | Change::Update { after: item, .. } => &item.title,
            Change::Same(_) | Change::Deleted => &self.snapshot.title,
        }
    }

    /// What will happen, e.g. "Finished, 4.5 stars" or "Now finished, notes".
    pub fn summary(&self) -> String {
        let parts = match &self.change {
            Change::Add(item) => {
                let mut parts = vec![item.status.label().to_owned()];
                if let Some(rating) = item.rating {
                    parts.push(stars(rating));
                }
                if item.kind == MediaKind::Game
                    && let Some(progress) = item.progress_text()
                {
                    parts.push(progress);
                }
                parts
            }
            Change::Update { before, after } => describe_update(before, after),
            Change::Same(_) => vec!["Up to date".to_owned()],
            Change::Deleted => vec!["Deleted earlier, so left out".to_owned()],
        };
        let mut summary = parts.join(", ");
        if let Some(first) = summary.get(..1) {
            summary = first.to_uppercase() + &summary[1..];
        }
        summary
    }
}

fn describe_update(before: &Item, after: &Item) -> Vec<String> {
    let mut parts = Vec::new();
    if before.status != after.status {
        parts.push(format!("now {}", after.status.label().to_lowercase()));
    }
    if before.rating != after.rating {
        parts.push(
            after
                .rating
                .map_or_else(|| "rating removed".to_owned(), stars),
        );
    }
    // Finishing completes the progress, which "now finished" already says.
    let just_finished = after.status == Status::Finished
        && before.status != Status::Finished
        && after.progress == after.progress_total;
    if (before.progress, before.progress_total) != (after.progress, after.progress_total)
        && !just_finished
    {
        match (
            after.progress,
            after.progress_total,
            after.kind.progress_unit(),
        ) {
            (None, Some(total), Some(unit)) => parts.push(format!("{total} {unit}")),
            _ => parts.extend(after.progress_text()),
        }
    }
    if (
        before.started_on,
        before.finished_on,
        &before.previous_finishes,
    ) != (
        after.started_on,
        after.finished_on,
        &after.previous_finishes,
    ) {
        parts.push("dates".to_owned());
    }
    if before.tags != after.tags {
        parts.push("tags".to_owned());
    }
    if before.notes != after.notes {
        parts.push("notes".to_owned());
    }
    if (
        &before.title,
        &before.creator,
        before.year,
        &before.platform,
    ) != (&after.title, &after.creator, after.year, &after.platform)
    {
        parts.push("details".to_owned());
    }
    parts
}

fn stars(rating: u8) -> String {
    let unit = if rating == 2 { "star" } else { "stars" };
    format!("{} {unit}", format_rating(rating))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Records left out on purpose: Steam games you didn't ask to add.
    pub left_out: usize,
}

impl Plan {
    pub fn added(&self) -> usize {
        self.count(|change| matches!(change, Change::Add(_)))
    }

    pub fn updated(&self) -> usize {
        self.count(|change| matches!(change, Change::Update { .. }))
    }

    pub fn same(&self) -> usize {
        self.count(|change| matches!(change, Change::Same(_)))
    }

    pub fn deleted(&self) -> usize {
        self.count(|change| matches!(change, Change::Deleted))
    }

    /// The steps that change something you'd see.
    pub fn changes(&self) -> impl Iterator<Item = &Step> {
        self.steps
            .iter()
            .filter(|step| matches!(step.change, Change::Add(_) | Change::Update { .. }))
    }

    fn count(&self, test: impl Fn(&Change) -> bool) -> usize {
        self.steps.iter().filter(|step| test(&step.change)).count()
    }
}

/// How much to trust what a source says.
#[derive(Clone, Copy)]
struct Rules {
    /// Steam's status is a guess from recent playtime, so it only ever moves
    /// a game along, and only when the guess changes.
    status_only_moves_on: bool,
    /// Steam knows how long you've played better than anyone.
    site_counts_progress: bool,
}

impl Rules {
    fn for_source(source: Source) -> Self {
        let steam = source == Source::Steam;
        Self {
            status_only_moves_on: steam,
            site_counts_progress: steam,
        }
    }
}

/// Works out what importing `batch` would do. New records are added only if
/// `include` says so; ones already in the library are always brought up to date.
pub fn plan(
    batch: &Batch,
    items: &[Item],
    links: &[Link],
    include: impl Fn(&Record) -> bool,
) -> Plan {
    let source = batch.source;
    let kind = source.kind();
    let rules = Rules::for_source(source);
    let links: HashMap<&str, &Link> = links
        .iter()
        .filter(|link| link.source == source)
        .map(|link| (link.ext_id.as_str(), link))
        .collect();
    let linked: HashSet<i64> = links.values().filter_map(|link| link.item_id).collect();
    let positions: HashMap<i64, usize> = items
        .iter()
        .enumerate()
        .filter_map(|(at, item)| Some((item.id?, at)))
        .collect();
    // Items that could be a record's match: right kind, not yet imported from this source.
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, item) in items.iter().enumerate() {
        if item.kind == kind && item.id.is_some_and(|id| !linked.contains(&id)) {
            by_title
                .entry(text::title_key(&item.title))
                .or_default()
                .push(at);
        }
    }

    // New plans join the backlog in the site's order: shelf position, then date added.
    let mut records: Vec<&Record> = batch.records.iter().collect();
    records.sort_by_key(|record| {
        (
            record.queue_position.unwrap_or(u32::MAX),
            record.added_on.unwrap_or(Date::MAX),
        )
    });

    let mut plan = Plan::default();
    let mut claimed: HashSet<i64> = HashSet::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for record in records {
        if !seen.insert(record.ext_id.as_str()) {
            continue;
        }
        let theirs = &record.fields;
        let step = |change| Step {
            ext_id: record.ext_id.clone(),
            change,
            snapshot: theirs.clone(),
            hint: record.hint.clone(),
        };
        let link = links.get(record.ext_id.as_str());
        if link.is_some_and(|link| link.item_id.is_none()) {
            plan.steps.push(step(Change::Deleted));
            continue;
        }
        let existing = link
            .and_then(|link| {
                let at = *positions.get(&link.item_id?)?;
                Some((at, Some(&link.snapshot)))
            })
            .filter(|&(at, _)| items[at].id.is_some_and(|id| !claimed.contains(&id)))
            .or_else(|| find_match(items, &by_title, &claimed, theirs).map(|at| (at, None)));
        match existing {
            Some((at, base)) => {
                let before = &items[at];
                let id = before.id.expect("only saved items are matched");
                claimed.insert(id);
                let after = merge(before, theirs, base, rules);
                plan.steps.push(step(if after == *before {
                    Change::Same(id)
                } else {
                    Change::Update {
                        before: before.clone(),
                        after,
                    }
                }));
            }
            None if include(record) => plan.steps.push(step(Change::Add(new_item(kind, record)))),
            None => plan.left_out += 1,
        }
    }
    plan
}

/// An item you already have that's the same book, film or game.
fn find_match(
    items: &[Item],
    by_title: &HashMap<String, Vec<usize>>,
    claimed: &HashSet<i64>,
    theirs: &Fields,
) -> Option<usize> {
    let candidates = by_title.get(&text::title_key(&theirs.title))?;
    let distance = |item: &Item| match (item.year, theirs.year) {
        (Some(ours), Some(theirs)) => (ours - theirs).abs(),
        _ => 1,
    };
    candidates
        .iter()
        .copied()
        .filter(|&at| {
            let item = &items[at];
            // Within a year, as sites disagree about release dates; further
            // apart it's a remake or a different book with the same name.
            item.id.is_some_and(|id| !claimed.contains(&id))
                && distance(item) <= 1
                && text::creators_match(&item.creator, &theirs.creator)
        })
        .min_by_key(|&at| distance(&items[at]))
}

fn merge(ours: &Item, theirs: &Fields, base: Option<&Fields>, rules: Rules) -> Item {
    let first_time = base.is_none();
    let empty = Fields::default();
    let base = base.unwrap_or(&empty);
    let mut item = ours.clone();
    item.title = pick(&ours.title, &theirs.title, &base.title);
    item.creator = pick(&ours.creator, &theirs.creator, &base.creator);
    item.year = pick(&ours.year, &theirs.year, &base.year);
    item.rating = pick(&ours.rating, &theirs.rating, &base.rating);
    item.progress_total = pick(
        &ours.progress_total,
        &theirs.progress_total,
        &base.progress_total,
    );
    item.progress = if rules.site_counts_progress {
        if first_time || theirs.progress != base.progress {
            theirs.progress.or(ours.progress)
        } else {
            ours.progress
        }
    } else {
        pick(&ours.progress, &theirs.progress, &base.progress)
    };
    item.platform = pick(&ours.platform, &theirs.platform, &base.platform);
    item.started_on = pick(&ours.started_on, &theirs.started_on, &base.started_on);
    item.finished_on = pick(&ours.finished_on, &theirs.finished_on, &base.finished_on);
    item.notes = pick(&ours.notes, &theirs.notes, &base.notes);
    item.tags = merge_tags(&ours.tags, &theirs.tags, &base.tags);
    item.previous_finishes = merge_dates(
        &ours.previous_finishes,
        &theirs.previous_finishes,
        &base.previous_finishes,
    );
    crate::model::tidy_finishes(&mut item.previous_finishes, item.finished_on);
    if let Some(status) = theirs.status {
        item.status = if first_time || rules.status_only_moves_on {
            let news = first_time || base.status != Some(status);
            if news && stage(status) > stage(ours.status) {
                status
            } else {
                ours.status
            }
        } else {
            pick(&Some(ours.status), &Some(status), &base.status).unwrap_or(ours.status)
        };
    }
    // Finishing completes the progress, as it does in the editor.
    if item.status == Status::Finished
        && ours.status != Status::Finished
        && item.kind.progress_has_total()
        && let Some(total) = item.progress_total
    {
        item.progress = Some(total);
    }
    item
}

/// The three-way choice: the site's value only if it changed there and not here.
fn pick<T: PartialEq + Clone>(ours: &T, theirs: &T, base: &T) -> T {
    if theirs != base && ours == base {
        theirs.clone()
    } else {
        ours.clone()
    }
}

/// Tags added on the site are added, tags removed there are removed, and
/// tags you added in the app stay.
fn merge_tags(ours: &str, theirs: &[String], base: &[String]) -> String {
    let lower = |tags: &[String]| -> HashSet<String> {
        tags.iter().map(|tag| tag.to_lowercase()).collect()
    };
    let (theirs_lower, base_lower) = (lower(theirs), lower(base));
    let current = text::split_tags(ours);
    let mut tags: Vec<String> = current
        .iter()
        .filter(|tag| {
            let tag = tag.to_lowercase();
            !(base_lower.contains(&tag) && !theirs_lower.contains(&tag))
        })
        .cloned()
        .collect();
    for tag in theirs {
        let lower = tag.to_lowercase();
        if !base_lower.contains(&lower) && !tags.iter().any(|have| have.to_lowercase() == lower) {
            tags.push(tag.clone());
        }
    }
    if tags == current {
        ours.to_owned()
    } else {
        tags.join(", ")
    }
}

/// Earlier finishes merge like tags: added or removed on the site comes
/// across, and ones you logged in the app stay.
fn merge_dates(ours: &[Date], theirs: &[Date], base: &[Date]) -> Vec<Date> {
    let mut days: Vec<Date> = ours
        .iter()
        .filter(|day| !(base.contains(day) && !theirs.contains(day)))
        .copied()
        .collect();
    days.extend(
        theirs
            .iter()
            .filter(|day| !base.contains(day) && !ours.contains(day)),
    );
    days.sort();
    days
}

/// How far along a status is, for moving things along but never back.
fn stage(status: Status) -> u8 {
    match status {
        Status::Planned => 0,
        Status::OnHold | Status::Dropped => 1,
        Status::InProgress => 2,
        Status::Finished => 3,
    }
}

fn new_item(kind: MediaKind, record: &Record) -> Item {
    let fields = &record.fields;
    let mut item = Item::new(kind, fields.title.clone());
    item.creator = fields.creator.clone();
    item.year = fields.year;
    item.status = record
        .new_status
        .or(fields.status)
        .unwrap_or(Status::Planned);
    item.rating = fields.rating;
    item.progress = fields.progress;
    item.progress_total = fields.progress_total;
    item.platform = fields.platform.clone();
    item.tags = fields.tags.join(", ");
    item.started_on = fields.started_on;
    item.finished_on = fields.finished_on;
    item.previous_finishes = fields.previous_finishes.clone();
    crate::model::tidy_finishes(&mut item.previous_finishes, item.finished_on);
    item.notes = fields.notes.clone();
    // "Added" is when you added it on the site.
    if let Some(day) = record.added_on
        && let Ok(noon) = day.at(12, 0, 0, 0).to_zoned_datetime(TimeZone::system())
    {
        item.created_at = noon.timestamp();
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{Group, goodreads};
    use jiff::{Timestamp, civil::date};

    fn goodreads_batch() -> Batch {
        goodreads::read(goodreads::tests::EXPORT.as_bytes(), "goodreads.csv").unwrap()
    }

    /// Saves what a plan adds and changes, the way the database would.
    fn apply(plan: &Plan, source: Source, items: &mut Vec<Item>, links: &mut Vec<Link>) {
        let mut next_id = items.iter().filter_map(|item| item.id).max().unwrap_or(0) + 1;
        for step in &plan.steps {
            let id = match &step.change {
                Change::Add(item) => {
                    let mut item = item.clone();
                    item.id = Some(next_id);
                    next_id += 1;
                    items.push(item);
                    next_id - 1
                }
                Change::Update { after, .. } => {
                    let id = after.id.unwrap();
                    *items.iter_mut().find(|item| item.id == Some(id)).unwrap() = after.clone();
                    id
                }
                Change::Same(id) => *id,
                Change::Deleted => continue,
            };
            links.retain(|link| !(link.source == source && link.ext_id == step.ext_id));
            links.push(Link {
                source,
                ext_id: step.ext_id.clone(),
                item_id: Some(id),
                snapshot: step.snapshot.clone(),
                hint: step.hint.clone(),
                synced_at: Timestamp::now(),
            });
        }
    }

    fn titled<'a>(items: &'a [Item], title: &str) -> &'a Item {
        items.iter().find(|item| item.title == title).unwrap()
    }

    fn saved(mut item: Item, id: i64) -> Item {
        item.id = Some(id);
        item
    }

    #[test]
    fn a_first_import_adds_everything_and_a_second_changes_nothing() {
        let batch = goodreads_batch();
        let (mut items, mut links) = (Vec::new(), Vec::new());
        let plan = plan(&batch, &items, &links, |_| true);
        assert_eq!((plan.added(), plan.updated(), plan.same()), (5, 0, 0));
        apply(&plan, Source::Goodreads, &mut items, &mut links);

        let dune = titled(&items, "Dune");
        assert_eq!(dune.status, Status::Finished);
        assert_eq!(dune.tags, "sci-fi, favourites");
        assert_eq!(
            crate::platform::local_date(dune.created_at),
            date(2022, 11, 2),
            "added on the day it was added to Goodreads"
        );

        let again = super::plan(&batch, &items, &links, |_| true);
        assert_eq!((again.added(), again.updated(), again.same()), (0, 0, 5));
    }

    #[test]
    fn new_plans_follow_the_shelf_order() {
        let plan = plan(&goodreads_batch(), &[], &[], |_| true);
        let planned: Vec<&str> = plan
            .steps
            .iter()
            .filter_map(|step| match &step.change {
                Change::Add(item) if item.status == Status::Planned => Some(item.title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            planned,
            ["Piranesi", "Snow Crash"],
            "#1 before #2 on to-read"
        );
    }

    #[test]
    fn changes_on_the_site_come_across_and_changes_in_the_app_stay() {
        let batch = goodreads_batch();
        let (mut items, mut links) = (Vec::new(), Vec::new());
        apply(
            &plan(&batch, &items, &links, |_| true),
            Source::Goodreads,
            &mut items,
            &mut links,
        );

        // In the app: a new rating for Snow Crash, a note on Piranesi, a tag on Dune.
        for item in &mut items {
            match item.title.as_str() {
                "Snow Crash" => item.rating = Some(6),
                "Piranesi" => item.notes = "Ask Sam about this".into(),
                "Dune" => item.tags = "sci-fi, favourites, reread".into(),
                _ => {}
            }
        }
        // On Goodreads: Snow Crash and Piranesi read and rated, Dune lost a shelf.
        let mut later = batch.clone();
        for record in &mut later.records {
            let fields = &mut record.fields;
            match fields.title.as_str() {
                "Snow Crash" | "Piranesi" => {
                    fields.status = Some(Status::Finished);
                    fields.finished_on = Some(date(2026, 12, 1));
                    fields.rating = Some(8);
                    fields.notes = "Wonderful".into();
                }
                "Dune" => fields.tags = vec!["sci-fi".into()],
                _ => {}
            }
        }
        let plan = plan(&later, &items, &links, |_| true);
        assert_eq!((plan.added(), plan.updated()), (0, 3));
        apply(&plan, Source::Goodreads, &mut items, &mut links);

        let snow_crash = titled(&items, "Snow Crash");
        assert_eq!(snow_crash.status, Status::Finished);
        assert_eq!(snow_crash.finished_on, Some(date(2026, 12, 1)));
        assert_eq!(
            snow_crash.rating,
            Some(6),
            "changed in both places: the app's rating stays"
        );
        assert_eq!(snow_crash.notes, "Wonderful", "changed on Goodreads only");

        let piranesi = titled(&items, "Piranesi");
        assert_eq!(piranesi.rating, Some(8));
        assert_eq!(piranesi.notes, "Ask Sam about this", "your note stays");

        assert_eq!(titled(&items, "Dune").tags, "sci-fi, reread");
    }

    #[test]
    fn items_you_already_have_are_matched_and_only_filled_in() {
        let mut mine = Item::new(MediaKind::Book, "dune");
        mine.creator = "Herbert".into();
        mine.status = Status::InProgress;
        mine.rating = Some(8);
        mine.notes = "Mine".into();
        let mut remake = Item::new(MediaKind::Book, "The Silmarillion");
        remake.year = Some(2077);
        let items = vec![saved(mine, 1), saved(remake, 2)];

        let plan = plan(&goodreads_batch(), &items, &[], |_| true);
        assert_eq!(
            (plan.added(), plan.updated()),
            (4, 1),
            "a different year is a different book"
        );
        let Change::Update { after, .. } = &plan
            .steps
            .iter()
            .find(|s| s.ext_id == "44767458")
            .unwrap()
            .change
        else {
            panic!("Dune should be an update");
        };
        assert_eq!(after.id, Some(1));
        assert_eq!(after.status, Status::Finished, "moved along");
        assert_eq!(after.rating, Some(8), "your rating stays");
        assert_eq!(after.notes, "Mine");
        assert_eq!(after.year, Some(1965), "blank filled in");
        assert_eq!(after.progress, Some(658), "finishing completes the pages");
        assert_eq!(after.title, "dune", "your title stays");
    }

    #[test]
    fn statuses_never_move_back_on_a_first_match() {
        let mut finished = Item::new(MediaKind::Book, "Snow Crash");
        finished.status = Status::Finished;
        let plan = plan(&goodreads_batch(), &[saved(finished, 7)], &[], |_| true);
        let step = plan.steps.iter().find(|s| s.ext_id == "49628").unwrap();
        let Change::Update { after, .. } = &step.change else {
            panic!("blanks should be filled in");
        };
        assert_eq!(
            after.status,
            Status::Finished,
            "to-read on Goodreads doesn't undo finishing it"
        );
        assert_eq!(after.creator, "Neal Stephenson");
    }

    #[test]
    fn deleted_items_stay_deleted() {
        let batch = goodreads_batch();
        let (mut items, mut links) = (Vec::new(), Vec::new());
        apply(
            &plan(&batch, &items, &links, |_| true),
            Source::Goodreads,
            &mut items,
            &mut links,
        );
        let dune_id = titled(&items, "Dune").id;
        items.retain(|item| item.id != dune_id);
        for link in &mut links {
            if link.item_id == dune_id {
                link.item_id = None;
            }
        }
        let plan = plan(&batch, &items, &links, |_| true);
        assert_eq!((plan.added(), plan.deleted(), plan.same()), (0, 1, 4));
    }

    fn steam_record(appid: u64, name: &str, hours: Option<u32>, group: Group) -> Record {
        let recent = group == Group::Recent;
        let mut record = Record::new(
            appid.to_string(),
            Fields {
                title: name.into(),
                platform: "Steam".into(),
                progress: hours,
                status: recent.then_some(Status::InProgress),
                ..Fields::default()
            },
        );
        record.group = group;
        record.new_status = Some(match group {
            Group::Recent => Status::InProgress,
            Group::Played => Status::OnHold,
            _ => Status::Planned,
        });
        record
    }

    fn steam_batch(records: Vec<Record>) -> Batch {
        Batch {
            source: Source::Steam,
            origin: "your Steam library".into(),
            records,
            skipped: 0,
        }
    }

    #[test]
    fn steam_adds_what_you_ask_for_and_updates_hours_for_the_rest() {
        let mut tracked = Item::new(MediaKind::Game, "Outer Wilds");
        tracked.progress = Some(3);
        tracked.platform = "PC".into();
        let items = vec![saved(tracked, 1)];
        let batch = steam_batch(vec![
            steam_record(753640, "Outer Wilds", Some(21), Group::Played),
            steam_record(1086940, "Baldur's Gate 3", Some(80), Group::Recent),
            steam_record(553420, "TUNIC", Some(4), Group::Played),
            steam_record(1245620, "ELDEN RING", None, Group::NeverPlayed),
        ]);
        let plan = plan(&batch, &items, &[], |record| record.group == Group::Recent);
        assert_eq!((plan.added(), plan.updated(), plan.left_out), (1, 1, 2));
        let Change::Update { after, .. } = &plan
            .steps
            .iter()
            .find(|s| s.ext_id == "753640")
            .unwrap()
            .change
        else {
            panic!("Outer Wilds should be updated");
        };
        assert_eq!(after.progress, Some(21), "Steam's hours win");
        assert_eq!(after.platform, "PC", "your platform stays");
        let added = plan.steps.iter().find(|s| s.ext_id == "1086940").unwrap();
        let Change::Add(game) = &added.change else {
            panic!("Baldur's Gate 3 should be added");
        };
        assert_eq!((game.status, game.progress), (Status::InProgress, Some(80)));
    }

    #[test]
    fn playing_again_restarts_a_game_once() {
        let batch =
            |hours, group| steam_batch(vec![steam_record(1, "Hades II", Some(hours), group)]);
        let (mut items, mut links) = (Vec::new(), Vec::new());
        apply(
            &plan(&batch(5, Group::Played), &items, &links, |_| true),
            Source::Steam,
            &mut items,
            &mut links,
        );
        assert_eq!(items[0].status, Status::OnHold);

        apply(
            &plan(&batch(9, Group::Recent), &items, &links, |_| true),
            Source::Steam,
            &mut items,
            &mut links,
        );
        assert_eq!(
            (items[0].status, items[0].progress),
            (Status::InProgress, Some(9))
        );

        // You put it on hold while Steam still counts it as recent: that sticks.
        items[0].status = Status::OnHold;
        let plan = plan(&batch(9, Group::Recent), &items, &links, |_| true);
        assert_eq!(plan.updated(), 0);

        // Hours you log yourself stay until Steam's count changes.
        items[0].progress = Some(12);
        assert_eq!(
            super::plan(&batch(9, Group::Recent), &items, &links, |_| true).updated(),
            0
        );
        let plan = super::plan(&batch(15, Group::Recent), &items, &links, |_| true);
        let Change::Update { after, .. } = &plan.steps[0].change else {
            panic!("new hours should come across");
        };
        assert_eq!((after.progress, after.status), (Some(15), Status::OnHold));
    }

    #[test]
    fn summaries_say_what_changes() {
        let plan = plan(&goodreads_batch(), &[], &[], |_| true);
        let dune = plan.steps.iter().find(|s| s.ext_id == "44767458").unwrap();
        assert_eq!(dune.title(), "Dune");
        assert_eq!(dune.summary(), "Finished, 5 stars");

        let before = saved(Item::new(MediaKind::Book, "Dune"), 1);
        let mut after = before.clone();
        after.status = Status::Finished;
        after.rating = Some(9);
        after.notes = "Great".into();
        assert_eq!(
            describe_update(&before, &after).join(", "),
            "now finished, 4.5 stars, notes"
        );

        let mut counted = before.clone();
        counted.progress_total = Some(399);
        assert_eq!(describe_update(&before, &counted), ["399 pages"]);
        let mut read = counted.clone();
        read.status = Status::Finished;
        read.progress = Some(399);
        assert_eq!(describe_update(&counted, &read), ["now finished"]);
    }
}
