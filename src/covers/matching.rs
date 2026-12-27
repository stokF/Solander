//! Deciding which search result is the thing you meant.
//!
//! Titles are compared after normalising case, punctuation and leading articles;
//! the year and creator, when both sides have them, nudge the score up or down.
//! Only results scoring at least [`AUTO_MATCH`] are used without asking.

use std::collections::HashSet;

use super::{Candidate, Query};
use crate::model::MediaKind;

/// Minimum score for a cover to be applied automatically.
/// An exact title alone (1.0) passes; a near title needs the year or creator to agree.
pub const AUTO_MATCH: f32 = 0.75;

/// Lower-case words of letters and digits, separated by single spaces,
/// with "&" read as "and" and a leading "the", "a" or "an" dropped.
pub fn normalise(text: &str) -> String {
    let words = words(text);
    let skip = usize::from(words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an"));
    words[skip..].join(" ")
}

fn words(text: &str) -> Vec<String> {
    text.replace('&', " and ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The part before a subtitle: "Dune: Part Two" gives "dune".
fn main_title(text: &str) -> String {
    let cut = text
        .find([':', '(', '–', '—'])
        .or_else(|| text.find(" - "))
        .unwrap_or(text.len());
    normalise(&text[..cut])
}

/// 1.0 for the same title, 0.8 when one is the other plus a subtitle,
/// otherwise a share of words in common (at most 0.7).
pub fn title_similarity(wanted: &str, found: &str) -> f32 {
    let (a, b) = (normalise(wanted), normalise(found));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if main_title(found) == a || main_title(wanted) == b {
        return 0.8;
    }
    let a: HashSet<&str> = a.split(' ').collect();
    let b: HashSet<&str> = b.split(' ').collect();
    let shared = a.intersection(&b).count() as f32;
    0.7 * 2.0 * shared / (a.len() + b.len()) as f32
}

/// Whether any significant word of the wanted creator appears in a found one,
/// so "Villeneuve" matches "Denis Villeneuve".
pub fn creators_match(wanted: &str, found: &[String]) -> bool {
    let wanted: HashSet<String> = words(wanted).into_iter().filter(|w| w.len() > 2).collect();
    found
        .iter()
        .any(|name| words(name).iter().any(|word| wanted.contains(word)))
}

pub fn score(query: &Query, candidate: &Candidate) -> f32 {
    let mut score = title_similarity(&query.title, &candidate.title);
    if let (Some(wanted), Some(found)) = (query.year, candidate.year) {
        score += match (wanted.abs_diff(found), query.kind) {
            (0, _) => 0.25,
            (1, _) => 0.1,
            // Editions and translations move a book's year about, so only a nudge.
            (_, MediaKind::Book) => -0.1,
            // Two or three years apart is usually a sequel or remake, not the same thing.
            (2..=3, _) => -0.3,
            _ => -0.4,
        };
    }
    if !query.creator.trim().is_empty() && !candidate.creators.is_empty() {
        score += if creators_match(&query.creator, &candidate.creators) {
            0.2
        } else {
            -0.15
        };
    }
    score
}

/// Scores the candidates and sorts them best first. The source's own order
/// breaks ties, since it usually reflects popularity.
pub fn rank(query: &Query, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    for (position, candidate) in candidates.iter_mut().enumerate() {
        candidate.score = score(query, candidate) - position as f32 * 0.002;
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::Source;

    fn query(kind: MediaKind, title: &str, creator: &str, year: Option<i32>) -> Query {
        Query {
            id: 1,
            kind,
            title: title.into(),
            creator: creator.into(),
            year,
            hint: None,
        }
    }

    fn found(title: &str, year: Option<i32>, creators: &[&str]) -> Candidate {
        Candidate {
            source: Source::Apple,
            key: title.into(),
            title: title.into(),
            year,
            creators: creators.iter().map(|c| c.to_string()).collect(),
            image_urls: vec![],
            score: 0.0,
            total: None,
        }
    }

    #[test]
    fn normalising_ignores_case_punctuation_and_articles() {
        assert_eq!(normalise("The Cuckoo's Egg"), "cuckoo s egg");
        assert_eq!(normalise("ELDEN RING"), "elden ring");
        assert_eq!(normalise("Mr. Robot"), "mr robot");
        assert_eq!(
            normalise("Hollow Knight: Silksong"),
            "hollow knight silksong"
        );
        assert_eq!(normalise("Dungeons & Dragons"), "dungeons and dragons");
        assert_eq!(normalise("The"), "the");
    }

    #[test]
    fn titles_compare_sensibly() {
        assert_eq!(title_similarity("Elden Ring", "ELDEN RING"), 1.0);
        assert_eq!(title_similarity("Baldur's Gate 3", "Baldur’s Gate 3"), 1.0);
        assert_eq!(title_similarity("Dune", "Dune: Part Two"), 0.8);
        assert!(title_similarity("Severance", "Severance Pay") < AUTO_MATCH);
        assert!(title_similarity("Arrival", "Departure") < 0.1);
    }

    #[test]
    fn year_and_creator_pick_the_right_one() {
        let bluey = query(MediaKind::Show, "Bluey", "", Some(2018));
        let ranked = rank(
            &bluey,
            vec![
                found("Bluey", Some(1976), &[]),
                found("Bluey", Some(2018), &[]),
            ],
        );
        assert_eq!(ranked[0].year, Some(2018));
        assert!(ranked[0].score >= AUTO_MATCH);
        assert!(ranked[1].score < AUTO_MATCH);

        let dune = query(MediaKind::Film, "Dune", "Denis Villeneuve", Some(2021));
        let ranked = rank(
            &dune,
            vec![
                found("Dune", Some(1984), &["David Lynch"]),
                found("Dune", Some(2021), &["Denis Villeneuve"]),
                found("Dune: Part Two", Some(2024), &["Denis Villeneuve"]),
            ],
        );
        assert_eq!(ranked[0].year, Some(2021));
        assert!(ranked[1].score < AUTO_MATCH && ranked[2].score < AUTO_MATCH);
    }

    #[test]
    fn book_years_are_forgiving() {
        let book = query(MediaKind::Book, "Dune", "Frank Herbert", Some(2005));
        let ranked = rank(&book, vec![found("Dune", Some(1965), &["Frank Herbert"])]);
        assert!(ranked[0].score >= AUTO_MATCH);
    }

    #[test]
    fn creators_match_on_surnames() {
        assert!(creators_match("Villeneuve", &["Denis Villeneuve".into()]));
        assert!(creators_match(
            "FromSoftware",
            &["FromSoftware, Inc.".into()]
        ));
        assert!(!creators_match("Andy Weir", &["Frank Herbert".into()]));
    }
}
