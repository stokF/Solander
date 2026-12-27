//! The numbers behind the stats page: what you finished in a year (or ever),
//! how much reading, watching and playing that was, and how you rated it.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::model::{Item, MediaKind, Status};

/// Which stretch of time the stats cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    /// Whatever year it is now, so the page moves on with the calendar.
    #[default]
    ThisYear,
    Year(i16),
    Ever,
}

impl Span {
    pub fn year(self, today: Date) -> Option<i16> {
        match self {
            Self::ThisYear => Some(today.year()),
            Self::Year(year) => Some(year),
            Self::Ever => None,
        }
    }

    fn contains(self, day: Date, today: Date) -> bool {
        self.year(today).is_none_or(|year| day.year() == year)
    }
}

/// One kind's totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindTotals {
    /// Times finished: a reread or rewatch counts again.
    pub finished: u32,
    /// How many of those were second (or later) times.
    pub again: u32,
    /// Pages, episodes or hours across those finishes.
    pub amount: u64,
}

/// One bar of the chart: finishes in a month (or a year), by kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    pub label: String,
    /// Indexed like [`MediaKind::ALL`].
    pub counts: [u32; 4],
    /// Each finish: the item's index and the day, in order.
    pub spines: Vec<(usize, Date)>,
}

impl Bar {
    pub fn total(&self) -> u32 {
        self.counts.iter().sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Indexed like [`MediaKind::ALL`].
    pub kinds: [KindTotals; 4],
    /// By month for a year, by year for all time.
    pub bars: Vec<Bar>,
    /// Rated items finished in the span, by rating: index 0 is half a star.
    pub ratings: [u32; 10],
    /// Indexes of the best-rated items finished in the span, best first.
    pub favourites: Vec<usize>,
    /// Years with something finished, newest first, to choose between.
    pub years: Vec<i16>,
}

impl Stats {
    pub fn finished(&self) -> u32 {
        self.kinds.iter().map(|kind| kind.finished).sum()
    }

    pub fn of(&self, kind: MediaKind) -> KindTotals {
        self.kinds[kind_index(kind)]
    }

    /// The average rating, in stars.
    pub fn average_rating(&self) -> Option<f32> {
        let count: u32 = self.ratings.iter().sum();
        let halves: u32 = self
            .ratings
            .iter()
            .zip(1u32..)
            .map(|(&times, rating)| times * rating)
            .sum();
        (count > 0).then(|| halves as f32 / count as f32 / 2.0)
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The longest run of years the all-time chart shows.
const MAX_YEARS: i16 = 12;

fn kind_index(kind: MediaKind) -> usize {
    MediaKind::ALL
        .iter()
        .position(|&other| other == kind)
        .unwrap_or(0)
}

/// What one finish adds up to: pages for a book, episodes for a show, hours
/// for a game. Films are counted, not measured.
fn amount(item: &Item) -> u64 {
    match item.kind {
        MediaKind::Book | MediaKind::Show => item.progress_total.or(item.progress),
        MediaKind::Game => item.progress,
        MediaKind::Film => None,
    }
    .map_or(0, u64::from)
}

/// Works out the stats for the items at `visible` (those matching the kind
/// and search you've chosen) over `span`.
pub fn compute(items: &[Item], visible: &[usize], span: Span, today: Date) -> Stats {
    let mut stats = Stats::default();
    let year = span.year(today);
    let first_year = match year {
        Some(_) => today.year(),
        None => visible
            .iter()
            .flat_map(|&index| items[index].finishes())
            .map(|day| day.year())
            .min()
            .unwrap_or(today.year())
            .max(today.year() - (MAX_YEARS - 1)),
    };
    stats.bars = match year {
        Some(_) => MONTHS
            .iter()
            .map(|month| Bar {
                label: (*month).to_owned(),
                counts: [0; 4],
                spines: Vec::new(),
            })
            .collect(),
        None => (first_year..=today.year())
            .map(|year| Bar {
                label: year.to_string(),
                counts: [0; 4],
                spines: Vec::new(),
            })
            .collect(),
    };

    let mut years = vec![today.year()];
    let mut favourites: Vec<(u8, Date, usize)> = Vec::new();
    for &index in visible {
        let item = &items[index];
        let kind = kind_index(item.kind);
        let finishes = item.finishes();
        years.extend(finishes.iter().map(|day| day.year()));
        let mut counted = false;
        let mut latest = None;
        for (nth, &day) in finishes.iter().enumerate() {
            if !span.contains(day, today) {
                continue;
            }
            let totals = &mut stats.kinds[kind];
            totals.finished += 1;
            totals.again += u32::from(nth > 0);
            totals.amount += amount(item);
            let bar = match year {
                Some(_) => usize::from(day.month() as u8 - 1),
                None => match usize::try_from(day.year() - first_year) {
                    Ok(at) => at,
                    Err(_) => continue,
                },
            };
            if let Some(bar) = stats.bars.get_mut(bar) {
                bar.counts[kind] += 1;
                bar.spines.push((index, day));
            }
            counted = true;
            latest = Some(day);
        }
        // Finished without a date: it counts toward all time only.
        if finishes.is_empty() && item.status == Status::Finished && year.is_none() {
            let totals = &mut stats.kinds[kind];
            totals.finished += 1;
            totals.amount += amount(item);
            counted = true;
        }
        if counted && let Some(rating) = item.rating.filter(|rating| (1..=10).contains(rating)) {
            stats.ratings[usize::from(rating - 1)] += 1;
            favourites.push((rating, latest.unwrap_or(Date::MIN), index));
        }
    }
    for bar in &mut stats.bars {
        bar.spines.sort_by_key(|&(index, day)| (day, index));
    }
    favourites.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    stats.favourites = favourites
        .into_iter()
        .take(6)
        .map(|(_, _, index)| index)
        .collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    stats.years = years;
    stats
}

/// The page's opening sentence, e.g. "In 2026 you finished 12 books
/// (4,210 pages), 18 films and 7 games (212 hours)."
pub fn summary(stats: &Stats, span: Span, today: Date) -> String {
    let parts: Vec<String> = MediaKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let totals = stats.of(kind);
            if totals.finished == 0 {
                return None;
            }
            let (one, many, unit) = match kind {
                MediaKind::Book => ("book", "books", Some(("page", "pages"))),
                MediaKind::Film => ("film", "films", None),
                MediaKind::Show => ("TV show", "TV shows", Some(("episode", "episodes"))),
                MediaKind::Game => ("game", "games", Some(("hour", "hours"))),
            };
            let mut part = counted(u64::from(totals.finished), one, many);
            if let Some((one, many)) = unit
                && totals.amount > 0
            {
                part.push_str(&format!(" ({})", counted(totals.amount, one, many)));
            }
            Some(part)
        })
        .collect();
    let list = match parts.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let again: u32 = stats.kinds.iter().map(|kind| kind.again).sum();
    let mut sentence = match (span.year(today), list.is_empty()) {
        (Some(year), true) if year == today.year() => "Nothing finished this year yet.".to_owned(),
        (Some(year), true) => format!("Nothing finished in {year}."),
        (None, true) => "Nothing finished yet.".to_owned(),
        (Some(year), false) => format!("In {year} you finished {list}."),
        (None, false) => format!("You've finished {list}."),
    };
    if again > 0 {
        sentence.push_str(&format!(" That includes {again} you'd finished before."));
    }
    sentence
}

fn counted(number: u64, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        thousands(number),
        if number == 1 { one } else { many }
    )
}

/// "4,210"
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn finished(kind: MediaKind, title: &str, day: Date, rating: Option<u8>) -> Item {
        let mut item = Item::new(kind, title);
        item.status = Status::Finished;
        item.finished_on = Some(day);
        item.rating = rating;
        item
    }

    fn library() -> Vec<Item> {
        let mut dune = finished(MediaKind::Book, "Dune", date(2026, 3, 14), Some(10));
        dune.progress_total = Some(617);
        dune.previous_finishes = vec![date(2019, 6, 1)];
        let mut arrival = finished(MediaKind::Film, "Arrival", date(2026, 3, 2), Some(9));
        arrival.previous_finishes = vec![date(2026, 1, 9), date(2023, 5, 2)];
        let mut hades = finished(MediaKind::Game, "Hades", date(2025, 11, 1), Some(8));
        hades.progress = Some(64);
        let mut severance = finished(MediaKind::Show, "Severance", date(2026, 7, 1), None);
        severance.progress_total = Some(19);
        let mut undated = Item::new(MediaKind::Film, "Heat");
        undated.status = Status::Finished;
        undated.rating = Some(7);
        let reading = Item::new(MediaKind::Book, "Piranesi");
        vec![dune, arrival, hades, severance, undated, reading]
    }

    fn all(items: &[Item]) -> Vec<usize> {
        (0..items.len()).collect()
    }

    #[test]
    fn a_year_counts_each_finish_in_it() {
        let items = library();
        let today = date(2026, 12, 25);
        let stats = compute(&items, &all(&items), Span::ThisYear, today);
        assert_eq!(
            stats.of(MediaKind::Book),
            KindTotals {
                finished: 1,
                again: 1,
                amount: 617
            }
        );
        assert_eq!(
            stats.of(MediaKind::Film),
            KindTotals {
                finished: 2,
                again: 2,
                amount: 0
            }
        );
        assert_eq!(stats.of(MediaKind::Show).amount, 19);
        assert_eq!(stats.of(MediaKind::Game).finished, 0, "Hades was last year");
        assert_eq!(stats.finished(), 4);
        assert_eq!(stats.bars.len(), 12);
        assert_eq!(stats.bars[0].total(), 1, "Arrival in January");
        assert_eq!(
            stats.bars[2].counts,
            [1, 1, 0, 0],
            "Dune and Arrival in March"
        );
        assert_eq!(stats.ratings[9], 1);
        assert_eq!(stats.ratings[8], 1);
        assert_eq!(stats.average_rating(), Some(4.75));
        assert_eq!(stats.favourites, [0, 1], "Dune, then Arrival");
        assert_eq!(stats.years, [2026, 2025, 2023, 2019]);
    }

    #[test]
    fn all_time_goes_year_by_year_and_counts_undated_finishes() {
        let items = library();
        let today = date(2026, 12, 25);
        let stats = compute(&items, &all(&items), Span::Ever, today);
        assert_eq!(stats.finished(), 8);
        assert_eq!(
            stats.of(MediaKind::Film).finished,
            4,
            "three Arrivals and Heat"
        );
        assert_eq!(stats.bars.first().unwrap().label, "2019");
        assert_eq!(stats.bars.last().unwrap().label, "2026");
        assert_eq!(
            stats.bars.iter().map(Bar::total).sum::<u32>(),
            7,
            "Heat has no date"
        );
        assert_eq!(stats.favourites.len(), 4);
    }

    #[test]
    fn long_histories_show_the_last_twelve_years() {
        let mut items = library();
        items[0].previous_finishes = vec![date(1990, 1, 1)];
        let stats = compute(&items, &all(&items), Span::Ever, date(2026, 12, 25));
        assert_eq!(stats.bars.len(), 12);
        assert_eq!(stats.bars[0].label, "2015");
        assert_eq!(
            stats.of(MediaKind::Book).finished,
            2,
            "older years still count"
        );
    }

    #[test]
    fn other_years_and_empty_ones() {
        let items = library();
        let stats = compute(&items, &all(&items), Span::Year(2025), date(2026, 12, 25));
        assert_eq!(
            stats.of(MediaKind::Game),
            KindTotals {
                finished: 1,
                again: 0,
                amount: 64
            }
        );
        let none = compute(&items, &[], Span::ThisYear, date(2026, 12, 25));
        assert_eq!((none.finished(), none.average_rating()), (0, None));
        assert_eq!(none.years, [2026]);
    }

    #[test]
    fn big_numbers_get_commas() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(4210), "4,210");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn the_summary_reads_as_a_sentence() {
        let items = library();
        let today = date(2026, 12, 25);
        let year = compute(&items, &all(&items), Span::ThisYear, today);
        assert_eq!(
            summary(&year, Span::ThisYear, today),
            "In 2026 you finished 1 book (617 pages), 2 films and 1 TV show (19 episodes). \
             That includes 3 you'd finished before."
        );
        let games = compute(&items, &[2], Span::Year(2025), today);
        assert_eq!(
            summary(&games, Span::Year(2025), today),
            "In 2025 you finished 1 game (64 hours)."
        );
        let none = compute(&items, &[], Span::ThisYear, today);
        assert_eq!(
            summary(&none, Span::ThisYear, today),
            "Nothing finished this year yet."
        );
        assert_eq!(
            summary(&none, Span::Year(2020), today),
            "Nothing finished in 2020."
        );
        assert_eq!(
            year.bars[2].spines,
            [(1, date(2026, 3, 2)), (0, date(2026, 3, 14))]
        );
    }
}
