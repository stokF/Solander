//! Filtering, searching and sorting the library.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::model::{Item, MediaKind, Status};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    #[default]
    Updated,
    Added,
    Title,
    Year,
    Rating,
}

impl SortKey {
    pub const ALL: [Self; 5] = [
        Self::Updated,
        Self::Added,
        Self::Title,
        Self::Year,
        Self::Rating,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Updated => "Recently updated",
            Self::Added => "Recently added",
            Self::Title => "Title",
            Self::Year => "Year",
            Self::Rating => "Rating",
        }
    }

    /// The direction that makes sense when you first pick this sort:
    /// newest and best first, titles A to Z.
    pub fn default_descending(self) -> bool {
        !matches!(self, Self::Title)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub kind: Option<MediaKind>,
    pub status: Option<Status>,
    /// Not saved between sessions.
    #[serde(skip)]
    pub search: String,
    pub sort: SortKey,
    pub descending: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            kind: None,
            status: None,
            search: String::new(),
            sort: SortKey::Updated,
            descending: true,
        }
    }
}

impl Filter {
    pub fn is_narrowed(&self) -> bool {
        self.kind.is_some() || self.status.is_some() || !self.search.trim().is_empty()
    }

    pub fn clear(&mut self) {
        self.kind = None;
        self.status = None;
        self.search.clear();
    }

    /// Picks a sort column; picking the current one again flips the direction.
    pub fn sort_by(&mut self, key: SortKey) {
        if self.sort == key {
            self.descending = !self.descending;
        } else {
            self.sort = key;
            self.descending = key.default_descending();
        }
    }

    /// Indices into `items` that pass the filter, in display order.
    pub fn apply(&self, items: &[Item]) -> Vec<usize> {
        let terms = self.search_terms();
        let mut visible: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.matches(item, &terms))
            .map(|(index, _)| index)
            .collect();
        let sort_titles: Vec<String> = items.iter().map(Item::sort_title).collect();
        visible.sort_by(|&a, &b| {
            self.compare(&items[a], &items[b])
                .then_with(|| sort_titles[a].cmp(&sort_titles[b]))
                .then_with(|| items[a].id.cmp(&items[b].id))
        });
        visible
    }

    /// Indices of the planned items that pass the kind and search filters, in
    /// backlog order: by kind, then in the order you've set. The status filter
    /// and sort don't apply here; a backlog has its own order.
    /// Everything of the chosen kind matching the search, whatever its
    /// status, for the stats page.
    pub fn everything(&self, items: &[Item]) -> Vec<usize> {
        let terms = self.search_terms();
        items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.matches_kind_and_search(item, &terms))
            .map(|(index, _)| index)
            .collect()
    }

    pub fn backlog(&self, items: &[Item]) -> Vec<usize> {
        let terms = self.search_terms();
        MediaKind::ALL
            .into_iter()
            .flat_map(|kind| backlog_order(items, kind))
            .filter(|&index| self.matches_kind_and_search(&items[index], &terms))
            .collect()
    }

    fn search_terms(&self) -> Vec<String> {
        self.search
            .split_whitespace()
            .map(str::to_lowercase)
            .collect()
    }

    fn matches(&self, item: &Item, terms: &[String]) -> bool {
        if self.status.is_some_and(|status| status != item.status) {
            return false;
        }
        self.matches_kind_and_search(item, terms)
    }

    fn matches_kind_and_search(&self, item: &Item, terms: &[String]) -> bool {
        if self.kind.is_some_and(|kind| kind != item.kind) {
            return false;
        }
        if terms.is_empty() {
            return true;
        }
        let haystack = [
            item.title.as_str(),
            item.creator.as_str(),
            item.platform.as_str(),
            item.tags.as_str(),
            item.notes.as_str(),
            &item.year.map(|year| year.to_string()).unwrap_or_default(),
        ]
        .join("\n")
        .to_lowercase();
        terms.iter().all(|term| haystack.contains(term.as_str()))
    }

    fn compare(&self, a: &Item, b: &Item) -> Ordering {
        let directed = |ordering: Ordering| {
            if self.descending {
                ordering.reverse()
            } else {
                ordering
            }
        };
        match self.sort {
            SortKey::Updated => directed(a.updated_at.cmp(&b.updated_at)),
            SortKey::Added => directed(a.created_at.cmp(&b.created_at)),
            SortKey::Title => directed(a.sort_title().cmp(&b.sort_title())),
            SortKey::Year => missing_last(a.year, b.year, directed),
            SortKey::Rating => missing_last(a.rating, b.rating, directed),
        }
    }
}

/// Indices of one kind's planned items, in backlog order: your order first,
/// then oldest first for anything not yet placed.
pub fn backlog_order(items: &[Item], kind: MediaKind) -> Vec<usize> {
    let mut order: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.kind == kind && item.status == Status::Planned)
        .map(|(index, _)| index)
        .collect();
    order.sort_by_key(|&index| {
        let item = &items[index];
        (
            item.backlog_rank.unwrap_or(i64::MAX),
            item.created_at,
            item.id,
        )
    });
    order
}

/// `order` with `id` moved to sit before whatever is at `target` now (or at
/// the end, when `target` is past the last). Unchanged if `id` isn't in it.
pub fn moved(order: &[i64], id: i64, target: usize) -> Vec<i64> {
    let mut moved = order.to_vec();
    let Some(from) = moved.iter().position(|&other| other == id) else {
        return moved;
    };
    moved.remove(from);
    let to = if target > from { target - 1 } else { target };
    moved.insert(to.min(moved.len()), id);
    moved
}

/// Items without a value go to the end whichever way you sort.
fn missing_last<T: Ord>(
    a: Option<T>,
    b: Option<T>,
    directed: impl Fn(Ordering) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => directed(a.cmp(&b)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Vec<Item> {
        let mut items = vec![
            Item::new(MediaKind::Book, "The Cuckoo's Egg"),
            Item::new(MediaKind::Film, "Arrival"),
            Item::new(MediaKind::Game, "Outer Wilds"),
            Item::new(MediaKind::Book, "Dune"),
        ];
        items[0].creator = "Clifford Stoll".into();
        items[0].tags = "security, non-fiction".into();
        items[0].rating = Some(8);
        items[0].year = Some(1989);
        items[1].rating = Some(9);
        items[1].year = Some(2016);
        items[2].status = Status::Finished;
        items[2].notes = "Best ending ever".into();
        items[3].status = Status::InProgress;
        items[3].year = Some(1965);
        for (i, item) in items.iter_mut().enumerate() {
            item.id = Some(i as i64 + 1);
        }
        items
    }

    fn titles(items: &[Item], order: &[usize]) -> Vec<String> {
        order.iter().map(|&i| items[i].title.clone()).collect()
    }

    #[test]
    fn no_filter_shows_everything() {
        let items = library();
        assert_eq!(Filter::default().apply(&items).len(), items.len());
    }

    #[test]
    fn filters_by_kind_and_status() {
        let items = library();
        let filter = Filter {
            kind: Some(MediaKind::Book),
            ..Filter::default()
        };
        assert_eq!(filter.apply(&items).len(), 2);

        let filter = Filter {
            kind: Some(MediaKind::Book),
            status: Some(Status::InProgress),
            ..Filter::default()
        };
        assert_eq!(titles(&items, &filter.apply(&items)), ["Dune"]);
    }

    #[test]
    fn search_matches_every_term_across_fields_ignoring_case() {
        let items = library();
        let search = |text: &str| {
            let filter = Filter {
                search: text.into(),
                ..Filter::default()
            };
            titles(&items, &filter.apply(&items))
        };
        assert_eq!(search("STOLL security"), ["The Cuckoo's Egg"]);
        assert_eq!(search("ending"), ["Outer Wilds"]);
        assert_eq!(search("1965"), ["Dune"]);
        assert!(search("stoll ending").is_empty());
    }

    #[test]
    fn title_sort_ignores_articles() {
        let items = library();
        let mut filter = Filter::default();
        filter.sort_by(SortKey::Title);
        assert!(!filter.descending);
        assert_eq!(
            titles(&items, &filter.apply(&items)),
            ["Arrival", "The Cuckoo's Egg", "Dune", "Outer Wilds"]
        );
    }

    #[test]
    fn unrated_items_sort_last_in_both_directions() {
        let items = library();
        let mut filter = Filter::default();
        filter.sort_by(SortKey::Rating);
        assert!(filter.descending);
        let order = titles(&items, &filter.apply(&items));
        assert_eq!(&order[..2], ["Arrival", "The Cuckoo's Egg"]);

        filter.sort_by(SortKey::Rating);
        assert!(!filter.descending);
        let order = titles(&items, &filter.apply(&items));
        assert_eq!(&order[..2], ["The Cuckoo's Egg", "Arrival"]);
        assert!(order[2..].iter().all(|t| t == "Outer Wilds" || t == "Dune"));
    }

    #[test]
    fn clear_keeps_the_sort() {
        let mut filter = Filter {
            kind: Some(MediaKind::Game),
            search: "x".into(),
            ..Filter::default()
        };
        filter.sort_by(SortKey::Year);
        filter.clear();
        assert!(!filter.is_narrowed());
        assert_eq!(filter.sort, SortKey::Year);
    }

    #[test]
    fn backlog_lists_plans_by_kind_then_in_your_order() {
        let mut items = library();
        items.push(Item::new(MediaKind::Book, "Piranesi"));
        items.push(Item::new(MediaKind::Book, "Snow Crash"));
        items[0].backlog_rank = Some(3); // The Cuckoo's Egg
        items[1].backlog_rank = Some(1); // Arrival
        items[4].backlog_rank = Some(2); // Piranesi
        items[5].backlog_rank = Some(1); // Snow Crash
        let mut filter = Filter {
            status: Some(Status::Finished),
            ..Filter::default()
        };
        let titles = |filter: &Filter| -> Vec<String> {
            filter
                .backlog(&items)
                .into_iter()
                .map(|index| items[index].title.clone())
                .collect()
        };
        // Books first, in rank order; then the film. The status filter doesn't apply.
        assert_eq!(
            titles(&filter),
            ["Snow Crash", "Piranesi", "The Cuckoo's Egg", "Arrival"]
        );
        filter.kind = Some(MediaKind::Film);
        assert_eq!(titles(&filter), ["Arrival"]);
        filter.kind = None;
        filter.search = "stoll".into();
        assert_eq!(titles(&filter), ["The Cuckoo's Egg"]);
    }

    #[test]
    fn moving_within_a_backlog() {
        let order = [10, 20, 30, 40];
        assert_eq!(moved(&order, 30, 0), [30, 10, 20, 40], "to the top");
        assert_eq!(moved(&order, 10, 4), [20, 30, 40, 10], "to the bottom");
        assert_eq!(
            moved(&order, 10, 2),
            [20, 10, 30, 40],
            "down one: before the item two along"
        );
        assert_eq!(moved(&order, 30, 1), [10, 30, 20, 40], "up one");
        assert_eq!(moved(&order, 20, 1), order, "onto itself");
        assert_eq!(moved(&order, 20, 2), order, "just below itself");
        assert_eq!(moved(&order, 99, 0), order, "not in the backlog");
        assert_eq!(moved(&order, 40, 99), order, "past the end");
    }
}
