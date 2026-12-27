//! The four sources: how to ask each one, and how to read its answer.
//!
//! The parsers are separate pure functions so they can be tested against
//! recorded responses, and they ignore fields they don't need, so small
//! changes on the sources' side don't break them.

use std::fmt;

use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};

use super::{
    Candidate, Hint, Query, Source,
    http::{host_of, is_secure},
    matching,
};
use crate::{import::text, model::MediaKind};

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    NotFound,
    RateLimited,
    /// The site turned the request down (401 or 403), as for a bad API key.
    Refused,
    /// "Stay offline" is on, so nothing was sent.
    Offline,
    /// The address doesn't start with https://, so nothing was sent.
    Insecure,
    Network(String),
    BadData(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "not found"),
            Self::RateLimited => write!(f, "the site asked us to slow down"),
            Self::Refused => write!(f, "the site refused the request"),
            Self::Offline => write!(f, "the app is set to stay offline"),
            Self::Insecure => write!(f, "only secure (https) addresses are used"),
            Self::Network(message) => write!(f, "{message}"),
            Self::BadData(message) => write!(f, "unexpected reply: {message}"),
        }
    }
}

/// The HTTP calls the sources need. The real one is [`super::http::HttpClient`];
/// tests use a fake that serves recorded responses.
pub trait Http: Send {
    fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, FetchError>;
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError>;

    /// Like `get_json`, with a secret such as an API key in a header. That
    /// keeps it out of the address, which can end up in logs and messages,
    /// and redirects aren't followed, so only the site it's for ever sees it.
    fn get_json_with_secret(
        &self,
        _url: &str,
        _query: &[(&str, String)],
        _header: &str,
        _secret: &str,
    ) -> Result<Value, FetchError> {
        Err(FetchError::Refused)
    }
}

/// Where each source lives. The demo can point them all at a local test server.
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub open_library: String,
    pub open_library_covers: String,
    pub itunes: String,
    pub tvmaze: String,
    pub steam_store: String,
    pub steam_api: String,
    /// Mirrors of Steam's image CDN, tried in order.
    pub steam_assets: Vec<String>,
    /// Where the sources keep their pictures. One starting with a dot also
    /// covers the sites under it.
    pub image_hosts: Vec<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            open_library: "https://openlibrary.org".into(),
            open_library_covers: "https://covers.openlibrary.org".into(),
            itunes: "https://itunes.apple.com".into(),
            tvmaze: "https://api.tvmaze.com".into(),
            steam_store: "https://store.steampowered.com".into(),
            steam_api: "https://api.steampowered.com".into(),
            steam_assets: vec![
                "https://shared.akamai.steamstatic.com/store_item_assets/".into(),
                "https://shared.fastly.steamstatic.com/store_item_assets/".into(),
            ],
            image_hosts: [
                "covers.openlibrary.org",
                ".mzstatic.com",
                "static.tvmaze.com",
                ".steamstatic.com",
            ]
            .map(str::to_owned)
            .to_vec(),
        }
    }
}

impl Endpoints {
    /// Every source at one base URL, e.g. a local test server.
    pub fn all_at(base: &str) -> Self {
        let base = base.trim_end_matches('/').to_owned();
        Self {
            open_library: base.clone(),
            open_library_covers: base.clone(),
            itunes: base.clone(),
            tvmaze: base.clone(),
            steam_store: base.clone(),
            steam_api: base.clone(),
            steam_assets: vec![format!("{base}/store_item_assets/")],
            image_hosts: vec![host_of(&base).to_owned()],
        }
    }

    /// Whether a picture's address, as given by a source, is where that
    /// source keeps pictures. A mistaken or tampered entry could otherwise
    /// send the app anywhere, including to devices on your own network.
    pub fn allows_image(&self, url: &str) -> bool {
        let host = host_of(url);
        is_secure(url)
            && self.image_hosts.iter().any(|allowed| {
                host == allowed || (allowed.starts_with('.') && host.ends_with(allowed.as_str()))
            })
    }
}

/// Searches the source for this kind of item and returns candidates, best first.
pub fn search(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
) -> Result<Vec<Candidate>, FetchError> {
    // An id from an import finds the exact edition or game, if the site knows it.
    match (&query.hint, query.kind) {
        (Some(Hint::Isbn(isbn)), MediaKind::Book) => {
            let found = book_by_isbn(http, endpoints, isbn)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        (Some(Hint::SteamApp(appid)), MediaKind::Game) => {
            if let Some(found) = game_by_appid(http, endpoints, query, *appid) {
                return Ok(vec![found]);
            }
        }
        _ => {}
    }
    let found = match query.kind {
        MediaKind::Book => books(http, endpoints, query)?,
        MediaKind::Film => itunes(http, endpoints, query, "movie")?,
        MediaKind::Show => shows(http, endpoints, query)?,
        MediaKind::Game => return games(http, endpoints, query),
    };
    Ok(matching::rank(query, found))
}

// ----- Books: Open Library, then Apple Books -----

fn books(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
) -> Result<Vec<Candidate>, FetchError> {
    let url = format!("{}/search.json", endpoints.open_library);
    let mut params = vec![
        ("title", query.title.clone()),
        (
            "fields",
            "key,title,author_name,first_publish_year,cover_i,number_of_pages_median".into(),
        ),
        ("limit", "10".into()),
    ];
    if !query.creator.trim().is_empty() {
        params.push(("author", query.creator.clone()));
    }
    let mut found = parse_open_library(
        &http.get_json(&url, &params)?,
        &endpoints.open_library_covers,
    );
    if found.is_empty() && params.len() > 3 {
        // The author may be spelled differently there; try the title alone.
        params.pop();
        found = parse_open_library(
            &http.get_json(&url, &params)?,
            &endpoints.open_library_covers,
        );
    }
    if found.is_empty() {
        found = itunes(http, endpoints, query, "ebook")?;
    }
    Ok(found)
}

/// Open Library's search knows editions by ISBN. (Its covers API does too,
/// but allows only 100 ISBN lookups every five minutes.)
fn book_by_isbn(
    http: &dyn Http,
    endpoints: &Endpoints,
    isbn: &str,
) -> Result<Vec<Candidate>, FetchError> {
    let json = http.get_json(
        &format!("{}/search.json", endpoints.open_library),
        &[
            ("q", format!("isbn:{isbn}")),
            (
                "fields",
                "key,title,author_name,first_publish_year,cover_i,number_of_pages_median".into(),
            ),
            ("limit", "1".into()),
        ],
    )?;
    let mut found = parse_open_library(&json, &endpoints.open_library_covers);
    for candidate in &mut found {
        candidate.score = 1.0;
    }
    Ok(found)
}

pub fn parse_open_library(json: &Value, covers_base: &str) -> Vec<Candidate> {
    array(&json["docs"])
        .filter_map(|doc| {
            let cover = doc["cover_i"].as_i64().filter(|&id| id > 0)?;
            Some(Candidate {
                source: Source::OpenLibrary,
                key: doc["key"].as_str().unwrap_or_default().to_owned(),
                title: doc["title"].as_str()?.to_owned(),
                year: doc["first_publish_year"].as_i64().and_then(text::year),
                creators: strings(&doc["author_name"]),
                // `default=false` gives a 404 instead of a blank placeholder.
                image_urls: vec![format!("{covers_base}/b/id/{cover}-L.jpg?default=false")],
                score: 0.0,
                total: doc["number_of_pages_median"]
                    .as_u64()
                    .and_then(text::amount),
            })
        })
        .collect()
}

// ----- Films (and fallback books): Apple -----

fn itunes(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
    media: &str,
) -> Result<Vec<Candidate>, FetchError> {
    let json = http.get_json(
        &format!("{}/search", endpoints.itunes),
        &[
            ("term", query.title.clone()),
            ("media", media.into()),
            ("entity", media.into()),
            ("limit", "10".into()),
            ("country", "US".into()),
        ],
    )?;
    Ok(parse_itunes(&json))
}

pub fn parse_itunes(json: &Value) -> Vec<Candidate> {
    array(&json["results"])
        .filter_map(|result| {
            let artwork = result["artworkUrl100"].as_str()?;
            let title = result["trackName"]
                .as_str()
                .or_else(|| result["collectionName"].as_str())?;
            Some(Candidate {
                source: Source::Apple,
                key: result["trackId"].as_i64().unwrap_or_default().to_string(),
                title: title.to_owned(),
                year: result["releaseDate"].as_str().and_then(leading_year),
                creators: strings(&result["artistName"]),
                image_urls: vec![larger_artwork(artwork, "600x900bb"), artwork.to_owned()],
                score: 0.0,
                total: None,
            })
        })
        .collect()
}

/// Apple artwork URLs end in a size such as `.../100x100bb.jpg`; asking for a
/// bigger box returns a bigger image. Other URLs are returned unchanged.
pub fn larger_artwork(url: &str, size: &str) -> String {
    let Some(slash) = url.rfind('/') else {
        return url.to_owned();
    };
    let (head, file) = url.split_at(slash + 1);
    let Some(dot) = file.find('.') else {
        return url.to_owned();
    };
    let name = &file[..dot];
    let is_size = name
        .strip_suffix("bb")
        .and_then(|dims| dims.split_once('x'))
        .is_some_and(|(w, h)| {
            !w.is_empty()
                && !h.is_empty()
                && (w.chars().chain(h.chars())).all(|c| c.is_ascii_digit())
        });
    if is_size {
        format!("{head}{size}{}", &file[dot..])
    } else {
        url.to_owned()
    }
}

// ----- TV shows: TVmaze -----

fn shows(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
) -> Result<Vec<Candidate>, FetchError> {
    let json = http.get_json(
        &format!("{}/search/shows", endpoints.tvmaze),
        &[("q", query.title.clone())],
    )?;
    Ok(parse_tvmaze(&json))
}

pub fn parse_tvmaze(json: &Value) -> Vec<Candidate> {
    array(json)
        .filter_map(|hit| {
            let show = &hit["show"];
            let image_urls: Vec<String> = ["original", "medium"]
                .iter()
                .filter_map(|size| show["image"][size].as_str())
                .map(str::to_owned)
                .collect();
            if image_urls.is_empty() {
                return None;
            }
            Some(Candidate {
                source: Source::TvMaze,
                key: show["id"].as_i64().unwrap_or_default().to_string(),
                title: show["name"].as_str()?.to_owned(),
                year: show["premiered"].as_str().and_then(leading_year),
                creators: Vec::new(),
                image_urls,
                score: 0.0,
                total: None,
            })
        })
        .collect()
}

// ----- Games: Steam -----

fn games(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
) -> Result<Vec<Candidate>, FetchError> {
    let json = http.get_json(
        &format!("{}/api/storesearch/", endpoints.steam_store),
        &[
            ("term", query.title.clone()),
            ("l", "english".into()),
            ("cc", "US".into()),
        ],
    )?;
    let mut found = matching::rank(query, parse_steam_search(&json, &endpoints.steam_assets));

    // Newer games keep their artwork at hashed paths that can't be guessed, so
    // ask Steam for the real paths (plus release year and developer) of the best few.
    let best: Vec<u64> = found
        .iter()
        .take(4)
        .filter_map(|c| c.key.parse().ok())
        .collect();
    if !best.is_empty()
        && let Ok(details) = steam_details(http, endpoints, &best)
    {
        for candidate in &mut found {
            if let Some(detail) = details
                .iter()
                .find(|d| d.appid.to_string() == candidate.key)
            {
                let mut urls = detail.image_urls.clone();
                urls.extend(std::mem::take(&mut candidate.image_urls));
                urls.dedup();
                candidate.image_urls = urls;
                candidate.year = detail.year.or(candidate.year);
                if !detail.developers.is_empty() {
                    candidate.creators = detail.developers.clone();
                }
            }
        }
        found = matching::rank(query, found);
    }
    Ok(found)
}

/// The game itself, when Steam gave its app id.
fn game_by_appid(
    http: &dyn Http,
    endpoints: &Endpoints,
    query: &Query,
    appid: u64,
) -> Option<Candidate> {
    let details = steam_details(http, endpoints, &[appid]).ok()?;
    let detail = details.into_iter().find(|detail| detail.appid == appid)?;
    let mut image_urls = detail.image_urls;
    image_urls.extend(guessed_steam_urls(appid, &endpoints.steam_assets));
    image_urls.dedup();
    Some(Candidate {
        source: Source::Steam,
        key: appid.to_string(),
        title: query.title.clone(),
        year: detail.year,
        creators: detail.developers,
        image_urls,
        score: 1.0,
        total: None,
    })
}

pub fn parse_steam_search(json: &Value, asset_bases: &[String]) -> Vec<Candidate> {
    array(&json["items"])
        .filter(|item| item["type"].as_str().is_none_or(|kind| kind == "app"))
        .filter_map(|item| {
            let appid = item["id"].as_u64()?;
            Some(Candidate {
                source: Source::Steam,
                key: appid.to_string(),
                title: item["name"].as_str()?.to_owned(),
                year: None,
                creators: Vec::new(),
                image_urls: guessed_steam_urls(appid, asset_bases),
                score: 0.0,
                total: None,
            })
        })
        .collect()
}

/// Where Steam kept library artwork before it moved to hashed paths. Still
/// right for many games, and only used if Steam's own answer doesn't say.
fn guessed_steam_urls(appid: u64, asset_bases: &[String]) -> Vec<String> {
    let Some(base) = asset_bases.first() else {
        return Vec::new();
    };
    [
        "library_600x900_2x.jpg",
        "library_600x900.jpg",
        "header.jpg",
    ]
    .iter()
    .map(|file| format!("{base}steam/apps/{appid}/{file}"))
    .collect()
}

#[derive(Debug, PartialEq)]
pub struct SteamDetails {
    pub appid: u64,
    pub year: Option<i32>,
    pub developers: Vec<String>,
    pub image_urls: Vec<String>,
}

fn steam_details(
    http: &dyn Http,
    endpoints: &Endpoints,
    appids: &[u64],
) -> Result<Vec<SteamDetails>, FetchError> {
    let request = json!({
        "ids": appids.iter().map(|appid| json!({ "appid": appid })).collect::<Vec<_>>(),
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true, "include_release": true, "include_basic_info": true },
    });
    let json = http.get_json(
        &format!("{}/IStoreBrowseService/GetItems/v1/", endpoints.steam_api),
        &[("input_json", request.to_string())],
    )?;
    Ok(parse_steam_items(&json, &endpoints.steam_assets))
}

pub fn parse_steam_items(json: &Value, asset_bases: &[String]) -> Vec<SteamDetails> {
    array(&json["response"]["store_items"])
        .filter_map(|item| {
            let appid = item["appid"].as_u64().or_else(|| item["id"].as_u64())?;
            let assets = &item["assets"];
            let mut image_urls = Vec::new();
            if let Some(format) = assets["asset_url_format"].as_str() {
                // Portrait library art first; the wide header is a last resort.
                for key in ["library_capsule_2x", "library_capsule", "header"] {
                    if let Some(file) = assets[key].as_str() {
                        for base in asset_bases {
                            image_urls
                                .push(format!("{base}{}", format.replace("${FILENAME}", file)));
                        }
                    }
                }
            }
            let release = &item["release"];
            let year = release["original_release_date"]
                .as_i64()
                .or_else(|| release["steam_release_date"].as_i64())
                .and_then(unix_year);
            let developers = array(&item["basic_info"]["developers"])
                .filter_map(|developer| developer["name"].as_str())
                .map(str::to_owned)
                .collect();
            Some(SteamDetails {
                appid,
                year,
                developers,
                image_urls,
            })
        })
        .collect()
}

// ----- Helpers -----

fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// A string or an array of strings, as a list.
fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// The year from a date like "2016-11-11T08:00:00Z" or "2022-02-18".
fn leading_year(date: &str) -> Option<i32> {
    date.get(..4)?
        .parse()
        .ok()
        .filter(|year| (1000..=9999).contains(year))
}

fn unix_year(seconds: i64) -> Option<i32> {
    let timestamp = Timestamp::from_second(seconds).ok()?;
    Some(i32::from(timestamp.to_zoned_datetime(TimeZone::UTC).year())).filter(|&year| year > 1970)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::RefCell, collections::HashMap};

    use super::*;

    /// Serves canned JSON by path and records what was asked.
    #[derive(Default)]
    pub struct FakeHttp {
        pub json: HashMap<String, Value>,
        pub bytes: HashMap<String, Vec<u8>>,
        pub asked: RefCell<Vec<String>>,
    }

    impl Http for FakeHttp {
        fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, FetchError> {
            let asked = format!(
                "{url}?{}",
                query
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("&")
            );
            self.asked.borrow_mut().push(asked.clone());
            self.json
                .iter()
                .find(|(key, _)| asked.contains(key.as_str()))
                .map(|(_, value)| value.clone())
                .ok_or(FetchError::NotFound)
        }

        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.asked.borrow_mut().push(url.to_owned());
            self.bytes.get(url).cloned().ok_or(FetchError::NotFound)
        }
    }

    fn query(kind: MediaKind, title: &str, creator: &str, year: Option<i32>) -> Query {
        Query {
            id: 7,
            kind,
            title: title.into(),
            creator: creator.into(),
            year,
            hint: None,
        }
    }

    #[test]
    fn open_library_results_become_cover_urls() {
        let json = json!({
            "numFound": 2,
            "docs": [
                { "key": "/works/OL893415W", "title": "Dune", "author_name": ["Frank Herbert"],
                  "first_publish_year": 1965, "cover_i": 11481354 },
                { "key": "/works/OL1W", "title": "Dune Messiah", "author_name": ["Frank Herbert"] }
            ]
        });
        let found = parse_open_library(&json, "https://covers.openlibrary.org");
        assert_eq!(found.len(), 1, "results without a cover are skipped");
        assert_eq!(found[0].title, "Dune");
        assert_eq!(found[0].year, Some(1965));
        assert_eq!(found[0].creators, ["Frank Herbert"]);
        assert_eq!(
            found[0].image_urls,
            ["https://covers.openlibrary.org/b/id/11481354-L.jpg?default=false"]
        );
    }

    #[test]
    fn apple_results_ask_for_bigger_artwork() {
        let json = json!({
            "resultCount": 1,
            "results": [{
                "wrapperType": "track", "kind": "feature-movie", "trackId": 1166213283,
                "trackName": "Arrival", "artistName": "Denis Villeneuve",
                "releaseDate": "2016-11-11T08:00:00Z",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Video/v4/ab/cd/poster.jpg/100x100bb.jpg"
            }]
        });
        let found = parse_itunes(&json);
        assert_eq!(found[0].year, Some(2016));
        assert_eq!(found[0].creators, ["Denis Villeneuve"]);
        assert_eq!(
            found[0].image_urls[0],
            "https://is1-ssl.mzstatic.com/image/thumb/Video/v4/ab/cd/poster.jpg/600x900bb.jpg"
        );
        assert_eq!(
            larger_artwork("https://x/y.jpg", "600x900bb"),
            "https://x/y.jpg"
        );
        assert_eq!(
            larger_artwork("https://x/abcbb.jpg", "600x900bb"),
            "https://x/abcbb.jpg"
        );
    }

    #[test]
    fn tvmaze_results_prefer_the_original_image() {
        let json = json!([
            { "score": 0.91, "show": { "id": 44933, "name": "Severance", "premiered": "2022-02-18",
                "image": { "medium": "https://static.tvmaze.com/m.jpg", "original": "https://static.tvmaze.com/o.jpg" } } },
            { "score": 0.4, "show": { "id": 1, "name": "Severance Pay", "premiered": null, "image": null } }
        ]);
        let found = parse_tvmaze(&json);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].year, Some(2022));
        assert_eq!(
            found[0].image_urls,
            [
                "https://static.tvmaze.com/o.jpg",
                "https://static.tvmaze.com/m.jpg"
            ]
        );
    }

    #[test]
    fn steam_details_use_the_real_asset_paths() {
        let bases = vec!["https://cdn.example/store_item_assets/".to_owned()];
        let json = json!({ "response": { "store_items": [{
            "appid": 753640, "name": "Outer Wilds",
            "release": { "steam_release_date": 1592409600, "original_release_date": 1559001600 },
            "basic_info": { "developers": [{ "name": "Mobius Digital" }] },
            "assets": {
                "asset_url_format": "steam/apps/753640/${FILENAME}?t=1716",
                "library_capsule": "0a1b2c/library_600x900.jpg",
                "library_capsule_2x": "0a1b2c/library_600x900_2x.jpg",
                "header": "header.jpg"
            }
        }]}});
        let details = parse_steam_items(&json, &bases);
        assert_eq!(details[0].appid, 753640);
        assert_eq!(details[0].year, Some(2019));
        assert_eq!(details[0].developers, ["Mobius Digital"]);
        assert_eq!(
            details[0].image_urls[0],
            "https://cdn.example/store_item_assets/steam/apps/753640/0a1b2c/library_600x900_2x.jpg?t=1716"
        );
        assert!(
            details[0]
                .image_urls
                .last()
                .unwrap()
                .contains("/header.jpg")
        );
    }

    #[test]
    fn steam_search_falls_back_to_guessed_urls_and_skips_non_apps() {
        let bases = vec!["https://cdn.example/a/".to_owned()];
        let json = json!({ "total": 2, "items": [
            { "type": "app", "name": "ELDEN RING", "id": 1245620, "tiny_image": "x" },
            { "type": "sub", "name": "ELDEN RING Bundle", "id": 9 }
        ]});
        let found = parse_steam_search(&json, &bases);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].image_urls[0],
            "https://cdn.example/a/steam/apps/1245620/library_600x900_2x.jpg"
        );
    }

    #[test]
    fn game_search_enriches_and_reranks_with_steam_details() {
        let endpoints = Endpoints::all_at("http://fake");
        let mut http = FakeHttp::default();
        http.json.insert(
            "/api/storesearch/".into(),
            json!({ "items": [
                { "type": "app", "name": "Outer Wilds - Echoes of the Eye", "id": 1622100 },
                { "type": "app", "name": "Outer Wilds", "id": 753640 }
            ]}),
        );
        http.json.insert(
            "/IStoreBrowseService/GetItems/".into(),
            json!({ "response": { "store_items": [{
                "appid": 753640, "release": { "original_release_date": 1559001600 },
                "basic_info": { "developers": [{ "name": "Mobius Digital" }] },
                "assets": { "asset_url_format": "steam/apps/753640/${FILENAME}", "library_capsule": "h/library_600x900.jpg" }
            }]}}),
        );
        let found = search(
            &http,
            &endpoints,
            &query(MediaKind::Game, "Outer Wilds", "Mobius Digital", Some(2019)),
        )
        .unwrap();
        assert_eq!(found[0].key, "753640");
        assert!(found[0].score >= matching::AUTO_MATCH + 0.3);
        assert_eq!(
            found[0].image_urls[0],
            "http://fake/store_item_assets/steam/apps/753640/h/library_600x900.jpg"
        );
        assert!(http.asked.borrow()[1].contains("input_json="));
    }

    #[test]
    fn books_retry_without_the_author_then_try_apple() {
        let endpoints = Endpoints::all_at("http://fake");
        let mut http = FakeHttp::default();
        http.json
            .insert("/search.json?".into(), json!({ "docs": [] }));
        http.json.insert(
            "media=ebook".into(),
            json!({ "results": [{ "trackName": "Obscure Zine", "artistName": "Someone",
                "artworkUrl100": "http://fake/art/100x100bb.jpg" }]}),
        );
        let found = search(
            &http,
            &endpoints,
            &query(MediaKind::Book, "Obscure Zine", "Someone", None),
        )
        .unwrap();
        assert_eq!(found[0].source, Source::Apple);
        let asked = http.asked.borrow();
        assert!(asked[0].contains("author=Someone"));
        assert!(!asked[1].contains("author="));
        assert!(asked[2].contains("media=ebook"));
    }

    #[test]
    fn pictures_only_come_from_where_the_sources_keep_them() {
        let endpoints = Endpoints::default();
        for url in [
            "https://covers.openlibrary.org/b/id/12345-L.jpg?default=false",
            "https://is1-ssl.mzstatic.com/image/thumb/Video/x.jpg/600x900bb.jpg",
            "https://static.tvmaze.com/uploads/images/original_untouched/1/1.jpg",
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/header.jpg",
        ] {
            assert!(endpoints.allows_image(url), "{url}");
        }
        for url in [
            "http://static.tvmaze.com/a.jpg",
            "https://192.168.1.1/reboot",
            "https://localhost/a.jpg",
            "https://evil.example/a.jpg",
            "https://static.tvmaze.com.evil.example/a.jpg",
            "https://static.tvmaze.com@evil.example/a.jpg",
            "https://evil.example\\static.tvmaze.com/a.jpg",
            "https://evilmzstatic.com/a.jpg",
            "file:///C:/Windows/win.ini",
        ] {
            assert!(!endpoints.allows_image(url), "{url} was allowed");
        }
    }

    #[test]
    fn unbelievable_numbers_are_left_out() {
        let found = parse_open_library(
            &json!({ "docs": [{ "title": "Dune", "cover_i": 1,
                "first_publish_year": 4_294_969_261_i64, "number_of_pages_median": 4_000_000_000_u64 }] }),
            "https://covers.openlibrary.org",
        );
        assert_eq!((found[0].year, found[0].total), (None, None));
    }

    #[test]
    fn dates_and_years_parse() {
        assert_eq!(leading_year("2016-11-11T08:00:00Z"), Some(2016));
        assert_eq!(leading_year("20"), None);
        assert_eq!(unix_year(1559001600), Some(2019));
        assert_eq!(unix_year(0), None);
    }

    #[test]
    fn import_ids_find_the_exact_book_or_game() {
        let endpoints = Endpoints::default();
        let mut http = FakeHttp::default();
        http.json.insert(
            "q=isbn:9780441013593".into(),
            json!({ "docs": [{ "key": "/works/OL1W", "title": "Dune", "author_name": ["Frank Herbert"],
                               "first_publish_year": 1965, "cover_i": 12345 }] }),
        );
        http.json.insert(
            "GetItems".into(),
            json!({ "response": { "store_items": [{ "appid": 753640,
                "assets": { "asset_url_format": "steam/apps/753640/${FILENAME}", "library_capsule": "x/library_600x900.jpg" } }] } }),
        );
        let mut book = query(MediaKind::Book, "Dune (Deluxe Edition)", "", None);
        book.hint = Some(Hint::Isbn("9780441013593".into()));
        let found = search(&http, &endpoints, &book).unwrap();
        assert_eq!((found.len(), found[0].score), (1, 1.0));
        assert!(found[0].image_urls[0].ends_with("/b/id/12345-L.jpg?default=false"));

        let mut game = query(MediaKind::Game, "Outer Wilds", "", None);
        game.hint = Some(Hint::SteamApp(753640));
        let found = search(&http, &endpoints, &game).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].image_urls[0].contains("753640/x/library_600x900.jpg"));
        assert!(
            !http
                .asked
                .borrow()
                .iter()
                .any(|asked| asked.contains("storesearch")),
            "no title search needed"
        );

        // A game Steam doesn't know any more falls back to searching by title.
        game.hint = Some(Hint::SteamApp(1));
        let _ = search(&http, &endpoints, &game);
        assert!(
            http.asked
                .borrow()
                .iter()
                .any(|asked| asked.contains("storesearch"))
        );
    }
}
