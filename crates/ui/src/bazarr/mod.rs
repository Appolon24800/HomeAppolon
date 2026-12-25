//! The screens of Bazarr.

pub(crate) mod library;
pub(crate) mod listing;
mod subtitles;
mod system;
mod wanted;

use api::Arr;
use api::bazarr::{Subtitle, SubtitleLanguage};
use gpui::prelude::*;
use gpui::{App, Div, Hsla, div, px};
use model::{AppType, ServerId};
use serde::{Deserialize, Serialize};

use crate::format;
use crate::kit::{Icon, Type as _};
use crate::shell::PageHandle;

/// Every page of a Bazarr server. Its first page lists those of [`entries`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Page {
    Library,
    Series { id: i64 },
    Movie { id: i64 },
    Episode { series: i64, id: i64 },
    Wanted,
    History,
    Blacklist,
    Settings,
    Languages,
    Profiles,
    Providers,
    Tasks,
    Jobs,
    Backups,
    Logs,
    Status,
}

/// What the first page of the server offers.
pub(crate) fn entries() -> Vec<(Icon, &'static str, Page)> {
    vec![
        (Icon::VideoLibrary, "Library", Page::Library),
        (Icon::Subtitles, "Wanted", Page::Wanted),
        (Icon::History, "History", Page::History),
        (Icon::Block, "Blacklist", Page::Blacklist),
    ]
}

/// The page behind the gear of the row of servers.
pub(crate) fn settings() -> Option<Page> {
    Some(Page::Settings)
}

pub(crate) fn build(server: ServerId, page: Page, cx: &mut App) -> PageHandle {
    let arr = Arr::new(&server, AppType::Bazarr);
    match page {
        Page::Library => PageHandle::new(|cx| library::Library::new(arr, cx), cx),
        Page::Series { id } => PageHandle::new(move |cx| subtitles::Series::new(arr, id, cx), cx),
        Page::Movie { id } => PageHandle::new(
            move |cx| subtitles::VideoPage::new(arr, api::bazarr::Video::Movie(id), cx),
            cx,
        ),
        Page::Episode { series, id } => PageHandle::new(
            move |cx| {
                let video = api::bazarr::Video::Episode {
                    series,
                    episode: id,
                };
                subtitles::VideoPage::new(arr, video, cx)
            },
            cx,
        ),
        Page::Wanted => PageHandle::new(|cx| wanted::Wanted::new(arr, cx), cx),
        Page::History => PageHandle::new(|cx| wanted::Events::history(arr, cx), cx),
        Page::Blacklist => PageHandle::new(|cx| wanted::Events::blacklist(arr, cx), cx),
        Page::Settings => PageHandle::new(|_| system::Settings { arr }, cx),
        Page::Languages => PageHandle::new(|cx| system::languages(arr, cx), cx),
        Page::Profiles => PageHandle::new(|cx| system::profiles(arr, cx), cx),
        Page::Providers => PageHandle::new(|cx| system::providers(arr, cx), cx),
        Page::Tasks => PageHandle::new(|cx| system::tasks(arr, cx), cx),
        Page::Jobs => PageHandle::new(|cx| system::jobs(arr, cx), cx),
        Page::Backups => PageHandle::new(|cx| system::backups(arr, cx), cx),
        Page::Logs => PageHandle::new(|cx| system::logs(arr, cx), cx),
        Page::Status => PageHandle::new(|cx| system::Status::new(arr, cx), cx),
    }
}

/// "English", "English (hearing impaired)", "French (forced)".
fn language_name(name: &str, code: &str, hi: bool, forced: bool) -> String {
    let name = if name.is_empty() { code } else { name };
    let note = match (hi, forced) {
        (true, _) => " (hearing impaired)",
        (false, true) => " (forced)",
        (false, false) => "",
    };
    format!("{name}{note}")
}

fn wanted_name(language: &SubtitleLanguage) -> String {
    language_name(
        &language.name,
        &language.code2,
        language.hi,
        language.forced,
    )
}

fn subtitle_name(subtitle: &Subtitle) -> String {
    language_name(
        &subtitle.name,
        &subtitle.code2,
        subtitle.hi,
        subtitle.forced,
    )
}

/// "en", "en HI": short enough for a row of several.
fn short(code: &str, hi: bool, forced: bool) -> String {
    let note = match (hi, forced) {
        (true, _) => " HI",
        (false, true) => " F",
        (false, false) => "",
    };
    format!("{}{note}", code.to_uppercase())
}

/// A small label in a tinted box.
pub(crate) fn pill(text: impl Into<gpui::SharedString>, back: Hsla, front: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(back)
        .label_medium()
        .text_color(front)
        .whitespace_nowrap()
        .child(text.into())
}

/// Puts something that is no button at the end of a row, as far from the edge as the icon of a
/// button is.
pub(crate) fn mark(child: impl IntoElement) -> Div {
    div().flex_none().pr(px(12.)).child(child)
}

/// A moment a server sent, as "5 min ago".
pub(crate) fn when(time: &api::When) -> String {
    format::parse_time(&time.0)
        .map(|time| format::ago(time.timestamp()))
        .unwrap_or_default()
}

/// The same for a time in the server's own zone, which Bazarr's log does not name. A home server
/// is in the zone of the phone.
fn local_when(time: &api::When) -> String {
    let text = time.0.trim().replace(' ', "T");
    text.parse::<jiff::civil::DateTime>()
        .ok()
        .and_then(|time| time.to_zoned(format::now().time_zone().clone()).ok())
        .map(|time| format::ago(time.timestamp()))
        .unwrap_or_else(|| when(time))
}

#[cfg(test)]
mod tests {
    use super::{language_name, local_when, when};
    use crate::format;

    #[test]
    fn a_log_time_is_in_the_zone_of_the_phone() {
        let now = format::now();
        let hour_ago = &now - jiff::Span::new().minutes(90);
        let local = hour_ago.strftime("%Y-%m-%d %H:%M:%S").to_string();
        assert_eq!(local_when(&local.as_str().into()), "1 h ago");
        let utc = hour_ago.timestamp().to_string();
        assert_eq!(when(&utc.as_str().into()), "1 h ago");
        assert_eq!(local_when(&"nonsense".into()), "");
    }

    #[test]
    fn a_language_says_what_kind_it_is() {
        assert_eq!(
            language_name("French", "fr", false, true),
            "French (forced)"
        );
        assert_eq!(
            language_name("", "fr", true, false),
            "fr (hearing impaired)"
        );
    }
}
