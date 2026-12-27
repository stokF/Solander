//! Tidying what the sites export: titles for matching, review HTML, dates.
//!
//! Text from outside also gets limits here. Real titles and reviews never
//! come near them, but a damaged or hostile file can hold megabytes in one
//! cell, which would then slow the app down every time it opened.

use jiff::civil::Date;

/// The longest title, name or tag kept, in characters.
const MAX_LINE: usize = 500;
/// The longest review or note kept, in characters.
const MAX_NOTES: usize = 100_000;
const MAX_TAGS: usize = 100;
/// The most pages, or hours, one item can have.
const MAX_AMOUNT: u32 = 1_000_000;

/// A title reduced to what tells books or films apart, for spotting one
/// you already have: case, accents, punctuation, a leading "The", "&" for
/// "and" and a Goodreads series note don't count.
pub fn title_key(title: &str) -> String {
    let mut key = String::with_capacity(title.len());
    let mut gap = true;
    for c in strip_series(title).chars().flat_map(char::to_lowercase) {
        let c = fold(c);
        if c.is_alphanumeric() {
            key.push(c);
            gap = false;
        } else if c == '&' {
            if !gap {
                key.push(' ');
            }
            key.push_str("and ");
            gap = true;
        } else if matches!(c, '\'' | '’' | 'ʼ') {
            // "Ender's Game" and "Enders Game" are the same book.
        } else if !gap {
            key.push(' ');
            gap = true;
        }
    }
    let key = key.trim_end();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = key.strip_prefix(article)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    key.to_owned()
}

/// Goodreads puts the series at the end of titles: "Leviathan Wakes (The
/// Expanse, #1)" becomes "Leviathan Wakes".
pub fn strip_series(title: &str) -> &str {
    let trimmed = title.trim();
    if trimmed.ends_with(')')
        && let Some(open) = trimmed.rfind('(')
    {
        let inside = &trimmed[open + 1..trimmed.len() - 1];
        let rest = trimmed[..open].trim_end();
        if inside.contains('#') && !rest.is_empty() {
            return rest;
        }
    }
    trimmed
}

/// Accented Latin letters as their plain forms, so "Shōgun" matches "Shogun".
fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Whether two author (or director) names could be the same person: they
/// share a name. Either being blank counts as a match.
pub fn creators_match(a: &str, b: &str) -> bool {
    let names = |text: &str| -> Vec<String> {
        text.chars()
            .flat_map(char::to_lowercase)
            .map(fold)
            .collect::<String>()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|name| name.chars().count() >= 3)
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (names(a), names(b));
    a.is_empty() || b.is_empty() || a.iter().any(|name| b.contains(name))
}

/// Text from the HTML in exported reviews: line breaks kept, tags dropped,
/// entities decoded.
pub fn plain_text(html: &str) -> String {
    // Tags take up room too, so allow for more HTML than the text it leaves.
    let html = start_of(html, MAX_NOTES * 4);
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let tag = &rest[start..];
        let Some(end) = tag.find('>') else {
            text.push_str(tag);
            rest = "";
            break;
        };
        let name = tag[1..end]
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(name.as_str(), "br" | "p" | "div" | "li" | "blockquote") {
            text.push('\n');
        }
        rest = &tag[end + 1..];
    }
    text.push_str(rest);
    let text = decode_entities(&text);

    // Trim each line and allow at most one blank line in a row.
    let mut tidy = String::with_capacity(text.len());
    let mut blank_lines = 0;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            blank_lines += 1;
            continue;
        }
        if !tidy.is_empty() {
            tidy.push_str(if blank_lines > 0 { "\n\n" } else { "\n" });
        }
        tidy.extend(line.chars().filter(|&c| !is_hidden(c)));
        blank_lines = 0;
    }
    cut(tidy, MAX_NOTES)
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let entity = &rest[start..];
        // Entities are short, so only look a little way ahead for the end.
        let end = entity.bytes().take(11).position(|byte| byte == b';');
        let decoded = end.and_then(|end| {
            let name = &entity[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &entity[end + 1..];
            }
            None => {
                out.push('&');
                rest = &entity[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// "2021/03/14" (Goodreads) or "2021-03-14" (Letterboxd).
pub fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().split(['/', '-']);
    let year = parts.next()?.trim().parse().ok()?;
    let month = parts.next()?.trim().parse().ok()?;
    let day = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Date::new(year, month, day).ok()
}

/// A title, a name or anything else on one line: runs of spaces become one,
/// hidden characters go, and it's kept to a sensible length.
pub fn one_line(text: &str) -> String {
    let mut line = String::new();
    for word in start_of(text, MAX_LINE * 4).split_whitespace() {
        let mut word = word.chars().filter(|&c| !is_hidden(c)).peekable();
        if word.peek().is_some() && !line.is_empty() {
            line.push(' ');
        }
        line.extend(word);
    }
    cut(line, MAX_LINE)
}

/// A page count or a number of hours, unless it's zero or beyond belief.
pub fn amount(amount: u64) -> Option<u32> {
    u32::try_from(amount)
        .ok()
        .filter(|amount| (1..=MAX_AMOUNT).contains(amount))
}

/// A year of release, if it could be one.
pub fn year(year: i64) -> Option<i32> {
    i32::try_from(year)
        .ok()
        .filter(|year| (1..=9999).contains(year))
}

/// Characters you can't see that change how text reads: control codes, and
/// the marks that switch writing direction, which can show "exe.gpj" as "jpg.exe".
fn is_hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// The first `max` characters.
fn start_of(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(end, _)| &text[..end])
}

/// Ends text that's too long with "…".
fn cut(mut text: String, max: usize) -> String {
    let end = start_of(&text, max).len();
    if end < text.len() {
        text.truncate(end);
        text.truncate(text.trim_end().len());
        text.push('…');
    }
    text
}

/// Comma-separated tags, tidied, without blanks or repeats.
pub fn split_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',').map(one_line).filter(|tag| !tag.is_empty()) {
        if tags.len() == MAX_TAGS {
            break;
        }
        if !tags.iter().any(|seen| seen.eq_ignore_ascii_case(&tag)) {
            tags.push(tag);
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_keys_ignore_what_does_not_tell_titles_apart() {
        assert_eq!(
            title_key("The Lord of the Rings: The Return of the King"),
            title_key("lord of the rings - the return of the king")
        );
        assert_eq!(title_key("Ender's Game"), title_key("Enders Game"));
        assert_eq!(title_key("Shōgun"), "shogun");
        assert_eq!(
            title_key("Leviathan Wakes (The Expanse, #1)"),
            "leviathan wakes"
        );
        assert_eq!(title_key("Pride & Prejudice"), "pride and prejudice");
        assert_eq!(title_key("A"), "a");
        assert_ne!(title_key("Dune"), title_key("Dune Messiah"));
    }

    #[test]
    fn series_notes_come_off_goodreads_titles() {
        assert_eq!(
            strip_series("Mistborn: The Final Empire (Mistborn, #1)"),
            "Mistborn: The Final Empire"
        );
        assert_eq!(
            strip_series("The Fellowship (Remastered)"),
            "The Fellowship (Remastered)"
        );
        assert_eq!(strip_series("(#1)"), "(#1)");
    }

    #[test]
    fn creators_match_on_a_shared_name() {
        assert!(creators_match("Frank Herbert", "Herbert, Frank"));
        assert!(creators_match("", "Anyone"));
        assert!(creators_match("Ursula K. Le Guin", "Ursula Le Guin"));
        assert!(
            creators_match("Frank Herbert", "Brian Herbert"),
            "a shared surname is enough"
        );
        assert!(!creators_match("Andy Weir", "Neal Stephenson"));
    }

    #[test]
    fn review_html_becomes_plain_text() {
        assert_eq!(
            plain_text(
                "Loved it.<br/><br/>  <i>Really</i> &amp; truly &#8212; 5&nbsp;stars<br />Again"
            ),
            "Loved it.\n\nReally & truly \u{2014} 5 stars\nAgain"
        );
        assert_eq!(plain_text("a < b and c & d"), "a < b and c & d");
        assert_eq!(plain_text(""), "");
    }

    #[test]
    fn lines_from_outside_are_tidied_and_kept_short() {
        assert_eq!(one_line("  Dune \t Messiah\n"), "Dune Messiah");
        assert_eq!(
            one_line("Dune\u{202e}gpj.exe\u{7} \u{0} \u{2066}now"),
            "Dunegpj.exe now"
        );
        // Accents, emoji and other alphabets are left alone.
        assert_eq!(
            one_line("Pokémon 👨‍👩‍👧 ポケモン بوكيمون"),
            "Pokémon 👨‍👩‍👧 ポケモン بوكيمون"
        );
        let long = one_line(&"é".repeat(5_000_000));
        assert_eq!(long.chars().count(), MAX_LINE + 1);
        assert!(long.ends_with("é…"));
        assert_eq!(one_line(&" ".repeat(5_000_000)), "");
    }

    #[test]
    fn long_or_hostile_reviews_are_cut_quickly() {
        let started = std::time::Instant::now();
        for piece in ["&", "<", "&#", "<a", "a ", "\n\n", "&amp;", "<b>x</b>"] {
            let text = plain_text(&piece.repeat(3_000_000));
            assert!(text.chars().count() <= MAX_NOTES + 1, "{piece:?}");
        }
        assert_eq!(split_tags(&"tag,".repeat(1_000_000)), ["tag"]);
        let many: String = (0..100_000).map(|n| format!("tag{n},")).collect();
        assert_eq!(split_tags(&many).len(), MAX_TAGS);
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
        assert_eq!(plain_text("a\u{7}b\u{202e}c\nd"), "abc\nd");
    }

    #[test]
    fn amounts_are_believable() {
        assert_eq!(amount(412), Some(412));
        assert_eq!(amount(0), None);
        assert_eq!(amount(u64::from(u32::MAX)), None);
        assert_eq!(amount(u64::MAX), None);
        assert_eq!(year(1965), Some(1965));
        assert_eq!(year(0), None);
        assert_eq!(year(i64::MIN), None);
        assert_eq!(year(i64::from(i32::MAX) + 1966), None);
    }

    #[test]
    fn dates_in_either_format() {
        assert_eq!(
            parse_date("2021/03/14"),
            Some(jiff::civil::date(2021, 3, 14))
        );
        assert_eq!(parse_date("2021-3-4"), Some(jiff::civil::date(2021, 3, 4)));
        assert_eq!(parse_date(""), None);
        assert_eq!(parse_date("2021/02/30"), None);
        assert_eq!(parse_date("14/03/2021/1"), None);
    }

    #[test]
    fn tags_split_without_repeats() {
        assert_eq!(
            split_tags(" sci-fi, Favourites,,sci-fi ,"),
            ["sci-fi", "Favourites"]
        );
    }
}
