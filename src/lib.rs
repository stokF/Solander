//! Solander: a private library for the books, films, TV shows and games you're into.
//!
//! A solander is the lidded, cloth-covered box that museums and libraries
//! keep precious books, prints and films in.

#![forbid(unsafe_code)]

pub mod app;
pub mod cover_art;
pub mod covers;
pub mod db;
pub mod editor;
pub mod episodes;
pub mod export;
#[cfg(test)]
mod hostile_input;
pub mod icon;
pub mod import;
pub mod import_view;
pub mod links;
pub mod model;
pub mod platform;
pub mod query;
pub mod samples;
pub mod secrets;
pub mod stats;
pub mod stats_view;
pub mod theme;
pub mod updates;
pub mod views;
pub mod widgets;

pub use app::{Prefs, TrackerApp, ViewMode};

/// Also names the folder everything is kept in: `%APPDATA%\Solander`.
pub const APP_NAME: &str = "Solander";

/// Window settings shared by the app and the demo.
pub fn native_options(size: [f32; 2]) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size(size)
            .with_min_inner_size([860.0, 480.0])
            .with_icon(icon::app_icon())
            // Lets you drop an image file on the window to use it as a cover.
            .with_drag_and_drop(true),
        ..Default::default()
    }
}
