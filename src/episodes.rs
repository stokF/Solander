//! Episode guides from TVmaze for the shows you track: how many episodes
//! have aired, which one you're up to, and when the next one airs.

use jiff::civil::Date;
use serde_json::Value;

use crate::{import::text::one_line, model::Status, widgets};

#[derive(Clone, Debug, PartialEq)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub name: String,
    pub airdate: Option<Date>,
}

impl Episode {
    /// "S2 E4"
    pub fn code(&self) -> String {
        format!("S{} E{}", self.season, self.number)
    }
}

/// A show's regular episodes (no specials), in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guide {
    pub episodes: Vec<Episode>,
}

/// What comes next for someone partway through a show.
#[derive(Clone, Debug, PartialEq)]
pub enum Next<'a> {
    /// This episode is out and unwatched; `more` are out after it.
    Watch { episode: &'a Episode, more: u32 },
    /// Everything out has been watched, and this one has an air date.
    Airs(&'a Episode),
    /// Everything out has been watched, and nothing more has a date.
    CaughtUp,
}

impl Guide {
    /// TVmaze's `/shows/{id}/episodes`, which leaves specials out.
    pub fn parse(json: &Value) -> Self {
        let mut episodes: Vec<Episode> = json
            .as_array()
            .into_iter()
            .flatten()
            .filter(|episode| {
                episode["type"]
                    .as_str()
                    .is_none_or(|kind| kind == "regular")
            })
            .filter_map(|episode| {
                Some(Episode {
                    season: u32::try_from(episode["season"].as_u64()?).ok()?,
                    number: u32::try_from(episode["number"].as_u64()?).ok()?,
                    name: one_line(episode["name"].as_str().unwrap_or_default()),
                    airdate: episode["airdate"].as_str().and_then(|day| day.parse().ok()),
                })
            })
            .collect();
        episodes.sort_by_key(|episode| (episode.season, episode.number));
        episodes.dedup_by_key(|episode| (episode.season, episode.number));
        Self { episodes }
    }

    /// Episodes out by `today`.
    pub fn aired(&self, today: Date) -> u32 {
        let aired = self
            .episodes
            .iter()
            .filter(|episode| episode.airdate.is_some_and(|day| day <= today))
            .count();
        u32::try_from(aired).unwrap_or(u32::MAX)
    }

    /// What's next after watching the first `watched` episodes.
    pub fn next(&self, watched: u32, today: Date) -> Next<'_> {
        let aired = self.aired(today);
        if watched < aired
            && let Some(episode) = self.episodes.get(watched as usize)
        {
            return Next::Watch {
                episode,
                more: aired - watched - 1,
            };
        }
        self.episodes
            .iter()
            .find(|episode| episode.airdate.is_some_and(|day| day > today))
            .map_or(Next::CaughtUp, Next::Airs)
    }

    /// A line for the detail panel, e.g. "Up next: S2 E4, “The Ice Road”".
    pub fn note(&self, watched: u32, status: Status, today: Date) -> Option<String> {
        // More watched than the guide has episodes: it's probably another
        // show of the same name, so better to say nothing.
        if self.episodes.is_empty() || watched as usize > self.episodes.len() {
            return None;
        }
        let named = |episode: &Episode| {
            if episode.name.is_empty() {
                episode.code()
            } else {
                format!("{}, “{}”", episode.code(), episode.name)
            }
        };
        Some(match (self.next(watched, today), status) {
            (Next::Watch { episode, more }, Status::Finished) => {
                let new = more + 1;
                let noun = if new == 1 { "episode" } else { "episodes" };
                format!(
                    "{new} new {noun} since you finished, from {}",
                    episode.code()
                )
            }
            (Next::Watch { episode, more: 0 }, _) => format!("Up next: {}", named(episode)),
            (Next::Watch { episode, more }, _) => {
                format!("Up next: {}, with {more} more out after it", named(episode))
            }
            (Next::Airs(episode), _) => format!(
                "Caught up. {} airs {}.",
                episode.code(),
                short_date(episode.airdate.unwrap_or(today), today)
            ),
            (Next::CaughtUp, _) => "Caught up with every episode so far.".to_owned(),
        })
    }
}

/// "3 Jan", or "3 Jan 2028" when it isn't this year.
fn short_date(day: Date, today: Date) -> String {
    let full = widgets::format_date(day);
    if day.year() == today.year() {
        full.trim_end_matches(&format!(" {}", day.year()))
            .to_owned()
    } else {
        full
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::json;

    fn guide() -> Guide {
        Guide::parse(&json!([
            { "season": 1, "number": 2, "name": "Second", "airdate": "2025-01-08", "type": "regular" },
            { "season": 1, "number": 1, "name": "Pilot", "airdate": "2025-01-01", "type": "regular" },
            { "season": 1, "number": null, "name": "Behind the scenes", "airdate": "2025-01-05", "type": "significant_special" },
            { "season": 2, "number": 1, "name": "Return", "airdate": "2026-12-01" },
            { "season": 2, "number": 2, "name": "", "airdate": "2027-01-03" },
            { "season": 2, "number": 3, "name": "Untitled", "airdate": "" }
        ]))
    }

    #[test]
    fn parses_regular_episodes_in_order() {
        let guide = guide();
        let codes: Vec<String> = guide.episodes.iter().map(Episode::code).collect();
        assert_eq!(codes, ["S1 E1", "S1 E2", "S2 E1", "S2 E2", "S2 E3"]);
        assert_eq!(guide.episodes[4].airdate, None);
        assert_eq!(guide.aired(date(2026, 12, 25)), 3);
        assert_eq!(guide.aired(date(2024, 12, 25)), 0);
    }

    #[test]
    fn says_what_comes_next() {
        let guide = guide();
        let today = date(2026, 12, 25);
        let next = |watched| guide.note(watched, Status::InProgress, today).unwrap();
        assert_eq!(next(0), "Up next: S1 E1, “Pilot”, with 2 more out after it");
        assert_eq!(next(2), "Up next: S2 E1, “Return”");
        assert_eq!(next(3), "Caught up. S2 E2 airs 3 Jan 2027.");
        assert_eq!(
            guide
                .note(3, Status::InProgress, date(2026, 12, 2))
                .unwrap(),
            "Caught up. S2 E2 airs 3 Jan 2027."
        );
        assert_eq!(
            guide.note(1, Status::Finished, today).unwrap(),
            "2 new episodes since you finished, from S1 E2"
        );
        let later = date(2027, 2, 1);
        assert_eq!(
            guide.note(4, Status::InProgress, later).unwrap(),
            "Caught up with every episode so far."
        );
        assert_eq!(Guide::default().note(0, Status::Planned, today), None);
        assert_eq!(guide.note(6, Status::InProgress, today), None);
    }

    #[test]
    fn dates_this_year_leave_the_year_off() {
        assert_eq!(short_date(date(2026, 3, 4), date(2026, 1, 1)), "4 Mar");
        assert_eq!(short_date(date(2027, 3, 4), date(2026, 1, 1)), "4 Mar 2027");
    }
}
