//! The screens of Prowlarr.

mod activity;
mod indexers;
mod search;
mod sync;

use api::{Arr, Indexer};
use gpui::App;
use model::{AppType, ServerId};
use serde::{Deserialize, Serialize};

use crate::kit::Icon;
use crate::providers::{self, Choose, Open};
use crate::route::Route;
use crate::shell::{self, PageHandle};

/// Every page of a Prowlarr server. Its first page lists those of [`entries`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Page {
    Search,
    Indexers,
    /// Adding or editing an indexer.
    Indexer(Open),
    /// Which indexers the applications get.
    Sync,
    History,
    Stats,
}

/// What the first page of the server offers.
pub(crate) fn entries() -> Vec<(Icon, &'static str, Page)> {
    vec![
        (Icon::Search, "Search", Page::Search),
        (Icon::RssFeed, "Indexers", Page::Indexers),
        (Icon::History, "History", Page::History),
        (Icon::BarChart, "Statistics", Page::Stats),
    ]
}

fn open(arr: &Arr, page: Page, cx: &mut App) {
    let server = arr.id.clone();
    shell::open(Route::Prowlarr { server, page }, cx);
}

pub(crate) fn build(server: ServerId, page: Page, cx: &mut App) -> PageHandle {
    let arr = Arr::new(&server, AppType::Prowlarr);
    match page {
        Page::Search => PageHandle::new(|cx| search::Search::new(arr, cx), cx),
        Page::Indexers => PageHandle::new(|cx| indexers::Indexers::new(arr, cx), cx),
        Page::Indexer(Open::Choose) => {
            let to = arr.clone();
            PageHandle::new(
                |cx| {
                    Choose::<Indexer>::new(
                        arr,
                        move |chosen, cx| open(&to, Page::Indexer(chosen), cx),
                        cx,
                    )
                },
                cx,
            )
        }
        Page::Indexer(which) => {
            PageHandle::new(|cx| providers::editor::<Indexer>(arr, which, cx), cx)
        }
        Page::Sync => PageHandle::new(|cx| sync::Sync::new(arr, cx), cx),
        Page::History => PageHandle::new(|cx| activity::History::new(arr, cx), cx),
        Page::Stats => PageHandle::new(|cx| activity::Stats::new(arr, cx), cx),
    }
}
