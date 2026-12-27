//! Looks for a newer release on GitHub, at most once a day.
//!
//! Only builds made by the GitHub workflow check, because they're the ones
//! that know which repository they came from: GitHub Actions sets
//! `GITHUB_REPOSITORY` while it builds. The check asks GitHub's public API
//! for the latest release and sends nothing about you or your library.
//! Updating stays up to you: the app only offers to open the release page,
//! and it builds that link itself rather than following one it was sent.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::covers::{FetchError, Http};

pub const API: &str = "https://api.github.com";

/// The version of this build, like "0.4.0".
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The repository this build came from, like "someone/solander", or
/// `None` for a build made on your own computer.
pub fn repository() -> Option<String> {
    #[cfg(debug_assertions)]
    if let Ok(repo) = std::env::var("SOLANDER_REPO") {
        return is_repository(&repo).then_some(repo);
    }
    option_env!("GITHUB_REPOSITORY")
        .filter(|repo| is_repository(repo))
        .map(str::to_owned)
}

/// Where GitHub's API lives. Debug builds can point it at a test server.
pub fn api_base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(server) = std::env::var("SOLANDER_UPDATE_SERVER") {
        return server;
    }
    API.to_owned()
}

/// "owner/name", each part made of the characters GitHub allows.
fn is_repository(text: &str) -> bool {
    let mut parts = text.split('/');
    let part_ok = |part: Option<&str>| {
        part.is_some_and(|part| {
            !part.is_empty()
                && part.len() <= 100
                && !part.chars().all(|c| c == '.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    part_ok(parts.next()) && part_ok(parts.next()) && parts.next().is_none()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// The release's tag, like "v0.5.0".
    pub tag: String,
}

impl Release {
    /// The version for showing, like "0.5.0".
    pub fn version(&self) -> &str {
        self.tag.trim_start_matches(['v', 'V'])
    }

    /// The release's page, where its notes and downloads are.
    pub fn page(&self, repository: &str) -> String {
        format!("https://github.com/{repository}/releases/tag/{}", self.tag)
    }

    pub fn is_newer_than(&self, version: &str) -> bool {
        match (numbers(&self.tag), numbers(version)) {
            (Some(theirs), Some(ours)) => theirs > ours,
            _ => false,
        }
    }
}

/// "v1.2.3", "1.2.3" or "1.2" as numbers. Anything with a suffix, like
/// "1.3.0-beta", isn't a finished release, so it gives `None`.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let mut numbers = [0u64; 3];
    let mut parts = version.split('.');
    for slot in &mut numbers {
        match parts.next() {
            Some(part) if !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) => {
                *slot = part.parse().ok()?;
            }
            Some(_) => return None,
            None => break,
        }
    }
    (parts.next().is_none() && !version.is_empty()).then_some(numbers)
}

/// The release in GitHub's answer, if it's a finished one with a tag we
/// can safely put in a link.
fn parse(json: &Value) -> Option<Release> {
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let tag = json["tag_name"].as_str()?;
    let safe = tag.len() <= 64
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    (safe && numbers(tag).is_some()).then(|| Release {
        tag: tag.to_owned(),
    })
}

/// Asks GitHub for the repository's latest release: `Ok(None)` when it
/// hasn't published one yet.
pub fn latest(http: &dyn Http, base: &str, repository: &str) -> Result<Option<Release>, String> {
    let url = format!(
        "{}/repos/{repository}/releases/latest",
        base.trim_end_matches('/')
    );
    match http.get_json(&url, &[]) {
        Ok(json) => Ok(parse(&json)),
        Err(FetchError::NotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    struct FakeGitHub {
        answer: Mutex<Option<Result<Value, FetchError>>>,
        asked: Mutex<Vec<String>>,
    }

    impl FakeGitHub {
        fn answering(answer: Result<Value, FetchError>) -> Self {
            Self {
                answer: Mutex::new(Some(answer)),
                asked: Mutex::new(Vec::new()),
            }
        }
    }

    impl Http for FakeGitHub {
        fn get_json(&self, url: &str, _query: &[(&str, String)]) -> Result<Value, FetchError> {
            self.asked.lock().unwrap().push(url.to_owned());
            self.answer.lock().unwrap().take().unwrap()
        }

        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            unreachable!("the update check only reads JSON")
        }
    }

    fn release(tag: &str) -> Release {
        Release {
            tag: tag.to_owned(),
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(release("v0.4.0").is_newer_than("0.3.0"));
        assert!(release("v0.10.0").is_newer_than("0.9.9"));
        assert!(release("1.0").is_newer_than("0.99.0"));
        assert!(!release("v0.4.0").is_newer_than("0.4.0"));
        assert!(!release("v0.3.9").is_newer_than("0.4.0"));
        // Unfinished or odd tags never count as newer.
        assert!(!release("v0.5.0-beta").is_newer_than("0.4.0"));
        assert!(!release("latest").is_newer_than("0.4.0"));
        assert!(!release("v1.2.3.4").is_newer_than("0.4.0"));
        assert_eq!(release("v0.5.0").version(), "0.5.0");
    }

    #[test]
    fn only_finished_releases_with_plain_tags_count() {
        let answer = |extra: Value| {
            let mut json = json!({
                "tag_name": "v0.5.0",
                "html_url": "https://example.com/somewhere-else",
                "draft": false,
                "prerelease": false
            });
            json.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            parse(&json)
        };
        assert_eq!(answer(json!({})), Some(release("v0.5.0")));
        assert_eq!(answer(json!({"draft": true})), None);
        assert_eq!(answer(json!({"prerelease": true})), None);
        assert_eq!(answer(json!({"tag_name": "v0.5.0\" onclick=\"x"})), None);
        assert_eq!(answer(json!({"tag_name": "../../evil"})), None);
        assert_eq!(answer(json!({"tag_name": 5})), None);
    }

    #[test]
    fn the_release_page_is_built_not_followed() {
        let github = FakeGitHub::answering(Ok(json!({
            "tag_name": "v0.5.0",
            "html_url": "https://example.com/not-github"
        })));
        let found = latest(&github, "https://api.github.com/", "someone/solander").unwrap();
        assert_eq!(
            github.asked.lock().unwrap().as_slice(),
            ["https://api.github.com/repos/someone/solander/releases/latest"]
        );
        assert_eq!(
            found.unwrap().page("someone/solander"),
            "https://github.com/someone/solander/releases/tag/v0.5.0"
        );
    }

    #[test]
    fn no_releases_yet_is_not_an_error_but_other_failures_are() {
        let none = FakeGitHub::answering(Err(FetchError::NotFound));
        assert_eq!(latest(&none, API, "a/b"), Ok(None));
        let offline = FakeGitHub::answering(Err(FetchError::Network("offline".into())));
        assert!(latest(&offline, API, "a/b").is_err());
        let limited = FakeGitHub::answering(Err(FetchError::RateLimited));
        assert!(latest(&limited, API, "a/b").is_err());
    }

    #[test]
    fn repository_names_are_checked() {
        assert!(is_repository("someone/solander"));
        assert!(is_repository("Some_One/media.tracker"));
        assert!(!is_repository("someone"));
        assert!(!is_repository("someone/"));
        assert!(!is_repository("a/b/c"));
        assert!(!is_repository("someone/media tracker"));
        assert!(!is_repository("someone/../x"));
        assert!(!is_repository("someone/.."));
    }
}
