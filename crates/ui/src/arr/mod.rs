//! Radarr, Sonarr and Lidarr. They answer the same questions with other words, so they share one
//! implementation. What differs is in [`item`].

mod activity;
pub(crate) mod add;
mod calendar;
mod collections;
mod detail;
mod edit;
mod files;
mod import;
pub(crate) mod item;
pub(crate) mod library;
mod queue;
mod releases;
mod rename;
pub(crate) mod settings;
mod wanted;

use api::Arr;
use gpui::App;
use model::{AppType, ServerId};
use serde::{Deserialize, Serialize};

use crate::hub;
use crate::kit::Icon;
use crate::route::Route;
use crate::shell::{self, PageHandle};
pub(crate) use activity::place;

/// What a manual search looks for, in a form that can be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Movie(i64),
    Episode(i64),
    Season(i64, i64),
    Album(i64, i64),
    Artist(i64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Page {
    Library,
    /// A movie, series or artist.
    Item(i64),
    Album {
        artist: i64,
        album: i64,
    },
    Releases {
        target: Target,
        title: String,
    },
    Import {
        #[serde(default)]
        folder: String,
        #[serde(default)]
        download: String,
        #[serde(default)]
        item: Option<i64>,
        #[serde(default)]
        season: Option<i64>,
    },
    Rename {
        item: i64,
        #[serde(default)]
        part: Option<i64>,
        /// Tags in the files instead of their names. Lidarr only.
        #[serde(default)]
        tags: bool,
    },
    Add {
        #[serde(default)]
        query: String,
    },
    /// The movies of the import lists and Radarr's recommendations.
    Discover,
    Collections,
    Collection(i64),
    Wanted,
    Queue,
    History,
    Blocklist,
    Calendar,
    Settings,
    Setting(settings::Page),
}

impl Page {
    pub fn add() -> Self {
        Self::Add {
            query: String::new(),
        }
    }
}

/// Whether an app is one of the three.
pub(crate) fn covers(app: AppType) -> bool {
    matches!(app, AppType::Radarr | AppType::Sonarr | AppType::Lidarr)
}

/// What the first page of a server offers.
pub(crate) fn entries(app: AppType) -> Vec<(Icon, &'static str, Page)> {
    let library = match app {
        AppType::Lidarr => Icon::LibraryMusic,
        AppType::Sonarr => Icon::Tv,
        _ => Icon::Movie,
    };
    vec![
        (library, "Library", Page::Library),
        (Icon::AddCircleOutline, "Add", Page::add()),
        (Icon::Download, "Queue", Page::Queue),
        (Icon::CalendarMonth, "Calendar", Page::Calendar),
        (Icon::HourglassEmpty, "Wanted", Page::Wanted),
        (Icon::History, "History", Page::History),
    ]
}

pub(crate) fn open_page(arr: &Arr, page: Page, cx: &mut App) {
    shell::open(
        Route::Arr {
            server: arr.id.clone(),
            page,
        },
        cx,
    );
}

pub(crate) fn open_item(arr: &Arr, id: i64, cx: &mut App) {
    open_page(arr, Page::Item(id), cx);
}

pub(crate) fn build(server: ServerId, page: Page, cx: &mut App) -> PageHandle {
    let app = hub::server(&server, cx).map_or(AppType::Radarr, |server| server.app);
    let arr = Arr::new(&server, app);
    match page {
        Page::Library => PageHandle::new(|cx| library::Library::new(arr, cx), cx),
        Page::Item(id) => match app {
            AppType::Lidarr => PageHandle::new(|cx| detail::ArtistPage::new(arr, id, cx), cx),
            AppType::Sonarr => PageHandle::new(|cx| detail::SeriesPage::new(arr, id, cx), cx),
            _ => PageHandle::new(|cx| detail::MoviePage::new(arr, id, cx), cx),
        },
        Page::Album { artist, album } => {
            PageHandle::new(|cx| detail::AlbumPage::new(arr, artist, album, cx), cx)
        }
        Page::Releases { target, title } => {
            PageHandle::new(|cx| releases::Releases::new(arr, target, title, cx), cx)
        }
        Page::Import {
            folder,
            download,
            item,
            season,
        } => PageHandle::new(
            |cx| import::Import::new(arr, folder, download, item, season, cx),
            cx,
        ),
        Page::Rename { item, part, tags } => {
            PageHandle::new(|cx| rename::Rename::new(arr, item, part, tags, cx), cx)
        }
        Page::Add { query } => PageHandle::new(|cx| add::Add::new(arr, query, cx), cx),
        Page::Discover => PageHandle::new(|cx| add::Discover::new(arr, cx), cx),
        Page::Collections => PageHandle::new(|cx| collections::Collections::new(arr, cx), cx),
        Page::Collection(id) => {
            PageHandle::new(|cx| collections::CollectionPage::new(arr, id, cx), cx)
        }
        Page::Wanted => PageHandle::new(|cx| wanted::Wanted::new(arr, cx), cx),
        Page::Queue => PageHandle::new(|cx| queue::Queue::new(arr, cx), cx),
        Page::History => PageHandle::new(|cx| activity::History::new(arr, cx), cx),
        Page::Blocklist => PageHandle::new(|cx| activity::Blocklist::new(arr, cx), cx),
        Page::Calendar => PageHandle::new(|cx| calendar::Calendar::new(arr, cx), cx),
        Page::Settings => PageHandle::new(|cx| settings::Settings::new(arr, cx), cx),
        Page::Setting(page) => settings::build(arr, page, cx),
    }
}
