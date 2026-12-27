//! Your Steam library and playtime, read with your own Steam Web API key.
//!
//! Steam only shares a library whose "Game details" are public, even with
//! the owner's key, and has no record of whether you finished a game. So
//! games you've played lately come in as in progress, and the rest are up to you.

use std::fmt;

use serde_json::Value;

use super::{Batch, Fields, Group, Record, Source, text};
use crate::{
    covers::{FetchError, Http},
    model::Status,
};

pub const API: &str = "https://api.steampowered.com";
/// Where you get a key.
pub const KEY_PAGE: &str = "https://steamcommunity.com/dev/apikey";
/// Where "Game details" can be made public.
pub const PRIVACY_PAGE: &str = "https://steamcommunity.com/my/edit/settings";

#[derive(Clone, Debug, PartialEq)]
pub struct OwnedGame {
    pub appid: u64,
    pub name: String,
    /// All-time playtime.
    pub minutes: u64,
    /// Playtime in the last two weeks.
    pub recent_minutes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    /// The 64-bit SteamID the profile resolved to.
    pub steam_id: String,
    pub games: Vec<OwnedGame>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SteamError {
    NoKey,
    /// Steam turned the key down.
    BadKey,
    /// No profile by that name, or nothing entered.
    NoProfile(String),
    /// The profile's game details aren't public.
    Private,
    Network(String),
}

impl fmt::Display for SteamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoKey => write!(f, "Enter your Steam Web API key."),
            Self::BadKey => write!(
                f,
                "Steam didn't accept the key. Check it on Steam's API key page."
            ),
            Self::NoProfile(name) if name.is_empty() => {
                write!(f, "Enter your Steam profile link or custom URL name.")
            }
            Self::NoProfile(name) => write!(f, "Steam has no profile called “{name}”."),
            Self::Private => write!(
                f,
                "Steam didn't share any games. In Steam's privacy settings, set Game details to \
                 Public, then try again."
            ),
            Self::Network(message) => write!(f, "Couldn't reach Steam: {message}"),
        }
    }
}

/// What was typed in the profile box.
#[derive(Clone, Debug, PartialEq)]
pub enum Profile {
    /// A 64-bit SteamID.
    Id(String),
    /// A custom URL name, to be looked up.
    Name(String),
    Missing,
}

/// Accepts a profile link (either kind), a custom URL name or a SteamID.
pub fn parse_profile(input: &str) -> Profile {
    let text = input.trim().trim_end_matches('/');
    if text.is_empty() {
        return Profile::Missing;
    }
    if is_steam_id(text) {
        return Profile::Id(text.to_owned());
    }
    if let Some((_, rest)) = text.split_once("/profiles/") {
        let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if is_steam_id(&id) {
            return Profile::Id(id);
        }
    }
    if let Some((_, rest)) = text.split_once("/id/")
        && let Some(name) = rest
            .split(['/', '?', '#'])
            .next()
            .filter(|name| !name.is_empty())
    {
        return Profile::Name(name.to_owned());
    }
    Profile::Name(text.to_owned())
}

fn is_steam_id(text: &str) -> bool {
    text.len() == 17 && text.starts_with("7656") && text.bytes().all(|b| b.is_ascii_digit())
}

/// Looks the profile up if need be, then reads its games.
pub fn fetch(http: &dyn Http, api: &str, key: &str, profile: &str) -> Result<Library, SteamError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(SteamError::NoKey);
    }
    let steam_id = match parse_profile(profile) {
        Profile::Id(id) => id,
        Profile::Name(name) => resolve_name(http, api, key, &name)?,
        Profile::Missing => return Err(SteamError::NoProfile(String::new())),
    };
    let json = ask(
        http,
        &format!("{api}/IPlayerService/GetOwnedGames/v1/"),
        &[
            ("steamid", steam_id.clone()),
            ("include_appinfo", "1".to_owned()),
            ("include_played_free_games", "1".to_owned()),
            ("format", "json".to_owned()),
        ],
        key,
    )?;
    Ok(Library {
        games: parse_owned_games(&json)?,
        steam_id,
    })
}

fn resolve_name(http: &dyn Http, api: &str, key: &str, name: &str) -> Result<String, SteamError> {
    let json = ask(
        http,
        &format!("{api}/ISteamUser/ResolveVanityURL/v1/"),
        &[("vanityurl", name.to_owned())],
        key,
    )?;
    let response = &json["response"];
    match response["steamid"].as_str() {
        Some(id) if response["success"].as_i64() == Some(1) && is_steam_id(id) => Ok(id.to_owned()),
        _ => Err(SteamError::NoProfile(name.to_owned())),
    }
}

/// Asks Steam with the key in a header, which Steam takes in place of the
/// usual `key` parameter and which keeps it out of the address. If Steam says
/// no, the parameter gets one try before the key is called wrong, in case a
/// method insists on it. Either way it only travels encrypted.
fn ask(
    http: &dyn Http,
    url: &str,
    query: &[(&str, String)],
    key: &str,
) -> Result<Value, SteamError> {
    http.get_json_with_secret(url, query, "x-webapi-key", key)
        .or_else(|error| match error {
            FetchError::Refused => {
                let mut query = query.to_vec();
                query.push(("key", key.to_owned()));
                http.get_json(url, &query)
            }
            error => Err(error),
        })
        .map_err(|error| failure(error, key))
}

/// Never lets the key into a message.
fn failure(error: FetchError, key: &str) -> SteamError {
    match error {
        FetchError::Refused => SteamError::BadKey,
        FetchError::RateLimited => {
            SteamError::Network("Steam asked to slow down. Try again in a minute.".to_owned())
        }
        FetchError::NotFound => SteamError::Network("Steam's API wasn't there.".to_owned()),
        FetchError::Offline | FetchError::Insecure => SteamError::Network(error.to_string()),
        FetchError::Network(message) | FetchError::BadData(message) => {
            SteamError::Network(message.replace(key, "…"))
        }
    }
}

pub fn parse_owned_games(json: &Value) -> Result<Vec<OwnedGame>, SteamError> {
    let response = &json["response"];
    let Some(games) = response["games"].as_array() else {
        // An account with no games says so; a private one says nothing at all.
        return if response["game_count"].as_u64() == Some(0) {
            Ok(Vec::new())
        } else {
            Err(SteamError::Private)
        };
    };
    Ok(games
        .iter()
        .filter_map(|game| {
            let name = tidy_name(game["name"].as_str()?);
            (!name.is_empty()).then(|| OwnedGame {
                appid: game["appid"].as_u64().unwrap_or(0),
                name,
                minutes: game["playtime_forever"].as_u64().unwrap_or(0),
                recent_minutes: game["playtime_2weeks"].as_u64().unwrap_or(0),
            })
        })
        .filter(|game| game.appid > 0)
        .collect())
}

/// "DOOM Eternal™" becomes "DOOM Eternal".
fn tidy_name(name: &str) -> String {
    text::one_line(&name.replace(['™', '®', '©'], ""))
}

/// Hours for the library, rounded, and at least one once you've played.
pub fn hours(minutes: u64) -> Option<u32> {
    if minutes == 0 {
        return None;
    }
    text::amount((minutes.saturating_add(30) / 60).max(1))
}

/// The games as import records, most played first.
pub fn batch(library: &Library) -> Batch {
    let mut games: Vec<&OwnedGame> = library.games.iter().collect();
    games.sort_by(|a, b| {
        (b.recent_minutes, b.minutes)
            .cmp(&(a.recent_minutes, a.minutes))
            .then_with(|| a.name.cmp(&b.name))
    });
    let records = games
        .into_iter()
        .map(|game| {
            let group = if game.recent_minutes > 0 {
                Group::Recent
            } else if game.minutes > 0 {
                Group::Played
            } else {
                Group::NeverPlayed
            };
            let fields = Fields {
                title: game.name.clone(),
                platform: "Steam".to_owned(),
                progress: hours(game.minutes),
                // Playing lately is the one thing Steam says about status.
                status: (group == Group::Recent).then_some(Status::InProgress),
                ..Fields::default()
            };
            let mut record = Record::new(game.appid.to_string(), fields);
            record.group = group;
            record.new_status = Some(match group {
                Group::Recent => Status::InProgress,
                Group::Played => Status::OnHold,
                Group::NeverPlayed | Group::Everything => Status::Planned,
            });
            record
        })
        .collect();
    Batch {
        source: Source::Steam,
        origin: "your Steam library".to_owned(),
        records,
        skipped: 0,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::HashMap, sync::Mutex};

    pub const OWNED: &str = r#"{"response":{"game_count":4,"games":[
        {"appid":753640,"name":"Outer Wilds","playtime_forever":1290,"img_icon_url":"x","rtime_last_played":1700000000},
        {"appid":1086940,"name":"Baldur's Gate 3","playtime_forever":4810,"playtime_2weeks":300},
        {"appid":553420,"name":"TUNIC™","playtime_forever":20},
        {"appid":1245620,"name":"ELDEN RING","playtime_forever":0}
    ]}}"#;

    #[derive(Debug, PartialEq)]
    pub struct Asked {
        url: String,
        query: Vec<(String, String)>,
        /// The header holding the key, and the key.
        secret: Option<(String, String)>,
    }

    /// Answers by path and records what it was asked.
    #[derive(Default)]
    pub struct FakeSteam {
        pub replies: HashMap<String, Result<Value, FetchError>>,
        /// Turns down requests with the key in a header, as some methods might.
        pub wants_parameter: bool,
        pub asked: Mutex<Vec<Asked>>,
    }

    impl FakeSteam {
        fn answer(
            &self,
            url: &str,
            query: &[(&str, String)],
            secret: Option<(&str, &str)>,
        ) -> Result<Value, FetchError> {
            let owned = |(k, v): (&str, &str)| (k.to_owned(), v.to_owned());
            self.asked.lock().unwrap().push(Asked {
                url: url.to_owned(),
                query: query.iter().map(|(k, v)| owned((k, v))).collect(),
                secret: secret.map(owned),
            });
            if self.wants_parameter && secret.is_some() {
                return Err(FetchError::Refused);
            }
            let path = url.trim_start_matches(API);
            self.replies
                .get(path)
                .cloned()
                .unwrap_or(Err(FetchError::NotFound))
        }
    }

    impl Http for FakeSteam {
        fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, FetchError> {
            self.answer(url, query, None)
        }

        fn get_json_with_secret(
            &self,
            url: &str,
            query: &[(&str, String)],
            header: &str,
            secret: &str,
        ) -> Result<Value, FetchError> {
            self.answer(url, query, Some((header, secret)))
        }

        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::NotFound)
        }
    }

    fn fake(owned: Result<Value, FetchError>) -> FakeSteam {
        let mut steam = FakeSteam::default();
        steam
            .replies
            .insert("/IPlayerService/GetOwnedGames/v1/".into(), owned);
        steam.replies.insert(
            "/ISteamUser/ResolveVanityURL/v1/".into(),
            Ok(json!({"response": {"steamid": "76561197960287930", "success": 1}})),
        );
        steam
    }

    #[test]
    fn profiles_can_be_given_any_way_steam_shows_them() {
        let id = Profile::Id("76561197960287930".into());
        assert_eq!(parse_profile("76561197960287930"), id);
        assert_eq!(
            parse_profile("https://steamcommunity.com/profiles/76561197960287930/"),
            id
        );
        assert_eq!(
            parse_profile("https://steamcommunity.com/id/gabelogannewell/games/?tab=all"),
            Profile::Name("gabelogannewell".into())
        );
        assert_eq!(parse_profile("  finn "), Profile::Name("finn".into()));
        assert_eq!(parse_profile(" "), Profile::Missing);
    }

    #[test]
    fn reads_the_library_after_looking_up_a_custom_url() {
        let steam = fake(Ok(serde_json::from_str(OWNED).unwrap()));
        let library = fetch(&steam, API, " KEY123 ", "steamcommunity.com/id/finn").unwrap();
        assert_eq!(library.steam_id, "76561197960287930");
        assert_eq!(library.games.len(), 4);
        assert_eq!(library.games[2].name, "TUNIC", "trademark sign removed");
        let asked = steam.asked.lock().unwrap();
        let parameter = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert_eq!(asked[0].query, [parameter("vanityurl", "finn")]);
        assert!(
            asked[1]
                .query
                .contains(&parameter("steamid", "76561197960287930"))
        );
        // The key goes in a header, never in the address.
        for request in asked.iter() {
            assert_eq!(request.secret, Some(parameter("x-webapi-key", "KEY123")));
            assert!(!request.url.contains("KEY123"));
        }
    }

    #[test]
    fn a_key_steam_wants_as_a_parameter_still_works() {
        let mut steam = fake(Ok(serde_json::from_str(OWNED).unwrap()));
        steam.wants_parameter = true;
        let library = fetch(&steam, API, "KEY123", "76561197960287930").unwrap();
        assert_eq!(library.games.len(), 4);
        let asked = steam.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(
            asked[1]
                .query
                .contains(&("key".to_owned(), "KEY123".to_owned()))
        );
    }

    #[test]
    fn explains_what_went_wrong() {
        let private = fake(Ok(json!({"response": {}})));
        assert_eq!(
            fetch(&private, API, "k", "76561197960287930"),
            Err(SteamError::Private)
        );
        let refused = fake(Err(FetchError::Refused));
        assert_eq!(
            fetch(&refused, API, "k", "76561197960287930"),
            Err(SteamError::BadKey)
        );
        let leaky = fake(Err(FetchError::Network("failed: ?key=SECRETKEY".into())));
        let message = fetch(&leaky, API, "SECRETKEY", "76561197960287930")
            .unwrap_err()
            .to_string();
        assert!(!message.contains("SECRETKEY"), "{message}");
        let mut unknown = fake(Ok(json!({})));
        unknown.replies.insert(
            "/ISteamUser/ResolveVanityURL/v1/".into(),
            Ok(json!({"response": {"success": 42, "message": "No match"}})),
        );
        assert_eq!(
            fetch(&unknown, API, "k", "nobody"),
            Err(SteamError::NoProfile("nobody".into()))
        );
        assert_eq!(fetch(&unknown, API, " ", "nobody"), Err(SteamError::NoKey));
        let empty = fake(Ok(json!({"response": {"game_count": 0}})));
        assert_eq!(
            fetch(&empty, API, "k", "76561197960287930").unwrap().games,
            []
        );
    }

    #[test]
    fn games_are_grouped_by_when_you_played_them() {
        let library = Library {
            steam_id: "76561197960287930".into(),
            games: parse_owned_games(&serde_json::from_str(OWNED).unwrap()).unwrap(),
        };
        let batch = batch(&library);
        let summary: Vec<(&str, Group, Option<u32>, Option<Status>)> = batch
            .records
            .iter()
            .map(|r| {
                (
                    r.fields.title.as_str(),
                    r.group,
                    r.fields.progress,
                    r.new_status,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "Baldur's Gate 3",
                    Group::Recent,
                    Some(80),
                    Some(Status::InProgress)
                ),
                ("Outer Wilds", Group::Played, Some(22), Some(Status::OnHold)),
                ("TUNIC", Group::Played, Some(1), Some(Status::OnHold)),
                (
                    "ELDEN RING",
                    Group::NeverPlayed,
                    None,
                    Some(Status::Planned)
                ),
            ]
        );
        assert_eq!(batch.records[0].fields.status, Some(Status::InProgress));
        assert_eq!(
            batch.records[1].fields.status, None,
            "Steam can't say it's finished"
        );
    }

    #[test]
    fn hours_round_to_the_nearest() {
        assert_eq!(hours(0), None);
        assert_eq!(hours(1), Some(1));
        assert_eq!(hours(89), Some(1));
        assert_eq!(hours(90), Some(2));
        assert_eq!(hours(1290), Some(22));
        assert_eq!(hours(u64::MAX), None);
    }
}
