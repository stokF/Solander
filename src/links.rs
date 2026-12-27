//! Opening web pages in your browser.
//!
//! Some addresses come from imported files, and anything handed to Windows as
//! a link can also start programs (`file:`, `ms-settings:` and so on). So only
//! secure links to the handful of sites the app knows are ever passed on.

use eframe::egui;

const SITES: [&str; 7] = [
    "boxd.it",
    "github.com",
    "letterboxd.com",
    "steamcommunity.com",
    "store.steampowered.com",
    "www.goodreads.com",
    "www.tvmaze.com",
];

/// Opens a page in the browser if it's on one of the sites the app links to.
/// Anything else is ignored.
pub fn open(ctx: &egui::Context, address: &str) {
    if is_known_page(address) {
        ctx.open_url(egui::OpenUrl::new_tab(address));
    }
}

pub fn is_known_page(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else {
        return false;
    };
    let (site, page) = rest.split_once('/').unwrap_or((rest, ""));
    SITES.contains(&site)
        && page
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        import::{Source, goodreads, letterboxd, steam},
        updates::Release,
    };

    #[test]
    fn every_page_the_app_links_to_is_allowed() {
        let release = Release {
            tag: "v0.5.0".to_owned(),
        };
        let pages = [
            goodreads::EXPORT_PAGE.to_owned(),
            letterboxd::EXPORT_PAGE.to_owned(),
            steam::KEY_PAGE.to_owned(),
            steam::PRIVACY_PAGE.to_owned(),
            Source::Goodreads.page("44767458", None).unwrap(),
            Source::Letterboxd
                .page("dune|2021", Some("boxd.it/lWsC"))
                .unwrap(),
            Source::Steam.page("753640", None).unwrap(),
            Source::Tvmaze.page("44933", None).unwrap(),
            release.page("some-one/solander"),
        ];
        for page in pages {
            assert!(is_known_page(&page), "{page}");
        }
    }

    #[test]
    fn nothing_else_reaches_the_browser() {
        for address in [
            "",
            "http://boxd.it/2bfi",
            "https://boxd.it.evil.example/2bfi",
            "https://boxd.it@evil.example/2bfi",
            "https://boxd.it:8443/2bfi",
            "https://evil.example/https://boxd.it/2bfi",
            "https://boxd.it/2bfi\" --utility-cmd-prefix=calc.exe \"",
            "https://boxd.it/2bfi&calc",
            "https://boxd.it/\\\\evil.example\\share",
            "HTTPS://boxd.it/2bfi",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:privacy",
            "javascript:alert(1)",
            "\\\\evil.example\\share\\a.exe",
        ] {
            assert!(!is_known_page(address), "{address:?} was allowed");
        }
    }
}
