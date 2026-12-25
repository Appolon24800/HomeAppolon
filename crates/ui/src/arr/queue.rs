//! What downloads and what waits to be imported.

use std::collections::HashSet;
use std::rc::Rc;

use api::{
    Arr, Paging, QueueItem, QueueRemoval, QueueState, TrackedDownloadState, TrackedDownloadStatus,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div, px};

use super::edit::fact;
use super::files::{format_names, language_names, quality_name, score};
use super::{Page as ArrPage, open_item, open_page};
use crate::action::Action;
use crate::form::sheet_title;
use crate::format;
use crate::kit::{
    Button, Checkbox, Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, col, empty,
    line, linear_progress, pull, skeleton_rows, stale_line,
};
use crate::load::{self, Paged};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;

pub struct Queue {
    arr: Arr,
    items: Entity<Paged<QueueItem>>,
    rows: Rc<Vec<QueueItem>>,
    picked: Option<HashSet<i64>>,
    list: Sections,
    _watch: Subscription,
}

/// How a download stands, in words, and whether that needs the user.
fn state(item: &QueueItem) -> (&'static str, Icon, bool) {
    use TrackedDownloadState as Tracked;
    let trouble = matches!(
        item.tracked_download_status,
        TrackedDownloadStatus::Warning | TrackedDownloadStatus::Error
    );
    match (&item.tracked_download_state, &item.status) {
        (Tracked::ImportBlocked, _) => ("Import blocked", Icon::Warning, true),
        (Tracked::ImportFailed, _) => ("Import failed", Icon::ErrorOutline, true),
        (Tracked::ImportPending, _) if trouble => ("Cannot import", Icon::Warning, true),
        (Tracked::ImportPending, _) => ("Waiting to import", Icon::Input, false),
        (Tracked::Importing, _) => ("Importing", Icon::Input, false),
        (Tracked::Imported, _) => ("Imported", Icon::CheckCircle, false),
        (
            Tracked::FailedPending
            | Tracked::Failed
            | Tracked::DownloadFailed
            | Tracked::DownloadFailedPending,
            _,
        )
        | (_, QueueState::Failed) => ("Failed", Icon::ErrorOutline, true),
        (_, QueueState::Paused) => ("Paused", Icon::Pause, false),
        (_, QueueState::Queued) => ("Queued", Icon::Schedule, false),
        (_, QueueState::Delay) => ("Delayed", Icon::Schedule, false),
        (_, QueueState::DownloadClientUnavailable) => {
            ("Download client not reachable", Icon::CloudOff, true)
        }
        (_, QueueState::Warning) => ("Needs attention", Icon::Warning, true),
        (_, QueueState::Completed) => ("Downloaded", Icon::CheckCircle, false),
        _ if trouble => ("Needs attention", Icon::Warning, true),
        _ => ("Downloading", Icon::Download, false),
    }
}

/// `1.02:03:04` or `00:12:30`, as .NET writes a length of time, in seconds.
fn seconds(text: &str) -> Option<i64> {
    let (days, clock) = match text.split_once('.') {
        Some((days, clock)) if clock.contains(':') => (days.parse::<i64>().ok()?, clock),
        _ => (0, text),
    };
    let mut parts = clock.split(':');
    let mut next = || -> Option<i64> {
        let part = parts.next()?;
        part.split('.').next()?.parse().ok()
    };
    let (hours, minutes, seconds) = (next()?, next()?, next()?);
    Some(days * 86400 + hours * 3600 + minutes * 60 + seconds)
}

fn subject(item: &QueueItem) -> String {
    if let Some(series) = &item.series {
        let episode = item
            .episode
            .as_ref()
            .map(|episode| episode.code())
            .or(item.season_number.map(super::detail::season_name))
            .unwrap_or_default();
        return format!("{} {episode}", series.title).trim_end().to_owned();
    }
    if let Some(artist) = &item.artist {
        let album = item
            .album
            .as_ref()
            .map(|album| album.title.clone())
            .unwrap_or_default();
        return format::joined([artist.artist_name.clone(), album]);
    }
    match &item.movie {
        Some(movie) => movie.title_and_year(),
        None => item.title.clone(),
    }
}

fn messages(item: &QueueItem) -> Vec<String> {
    let mut all: Vec<String> = item
        .status_messages
        .iter()
        .flat_map(|message| match message.messages.is_empty() {
            true => vec![message.title.clone()],
            false => message.messages.clone(),
        })
        .chain([item.error_message.clone()])
        .filter(|message| !message.trim().is_empty())
        .collect();
    all.dedup();
    all
}

impl Queue {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let asked = arr.clone();
        let items = cx.new(|cx| {
            Paged::new(
                move |page| asked.queue(&Paging::first(100).page(page).sort("timeleft", false)),
                cx,
            )
        });
        let watch = cx.observe(&items, |this: &mut Self, items, cx| {
            this.rows = Rc::new(items.read(cx).rows(|item| item.id, cx));
            this.list.set(vec![Section::new("", this.rows.len())]);
            if let Some(picked) = &mut this.picked {
                let there: HashSet<_> = this.rows.iter().map(|item| item.id).collect();
                picked.retain(|id| there.contains(id));
            }
            cx.notify();
        });
        let list = Sections::default();
        let more = items.downgrade();
        list.on_scroll_near_end(move |_, cx| {
            more.update(cx, |items, cx| items.more(cx)).ok();
        });
        Self {
            arr,
            items,
            rows: Rc::default(),
            picked: None,
            list,
            _watch: watch,
        }
    }

    fn row(&self, item: &QueueItem, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let (says, icon, bad) = state(item);
        let id = item.id;
        let share = match item.size > 0. {
            true => Some(((item.size - item.sizeleft) / item.size) as f32),
            false => None,
        };
        let moving = matches!(
            item.status,
            QueueState::Downloading | QueueState::Queued | QueueState::Paused
        );
        let left = seconds(&item.timeleft)
            .filter(|_| item.status == QueueState::Downloading)
            .map(|left| format!("{} left", format::duration(left)))
            .unwrap_or_default();
        let done = match item.size > 0. && moving {
            true => format!(
                "{} of {}",
                format::bytes((item.size - item.sizeleft) as i64),
                format::bytes(item.size as i64)
            ),
            false => String::new(),
        };
        let color = match (bad, item.status == QueueState::Downloading) {
            (true, _) => scheme.error,
            (false, true) => scheme.primary,
            _ => scheme.on_surface_variant,
        };
        let problem = messages(item).into_iter().next().filter(|_| bad);
        let picked = self.picked.as_ref().map(|picked| picked.contains(&id));
        let removed = item.clone();
        Row::new(("download", id as usize), subject(item))
            .single()
            .line(format::joined([
                quality_name(item.quality.as_ref()),
                item.download_client.clone(),
                item.indexer.clone(),
            ]))
            .colored_line(
                format::joined([says.to_owned(), done, left]),
                if bad {
                    scheme.error
                } else {
                    scheme.on_surface_variant
                },
            )
            .when_some(problem, |row, problem| row.long_line(problem))
            .when(moving, |row| {
                row.below(
                    div()
                        .pt(px(6.))
                        .pb(px(2.))
                        .child(linear_progress(share, cx)),
                )
            })
            .leading(match picked {
                Some(on) => div()
                    .m(px(-12.))
                    .child(Checkbox::new("check", on, "Select"))
                    .into_any_element(),
                None => icon.sized(px(24.), color).into_any_element(),
            })
            .selected(picked == Some(true))
            .when(picked.is_none(), |row| {
                row.trailing(IconButton::new("remove", Icon::Close, "Remove").on_click(
                    cx.listener(move |this, _, _, cx| {
                        remove_dialog(&this.arr, vec![removed.clone()], |_| {}, cx);
                    }),
                ))
            })
            .on_hold(cx.listener(move |this, _, _, cx| {
                this.picked.get_or_insert_default().insert(id);
                cx.notify();
            }))
            .on_click(cx.listener({
                let item = item.clone();
                move |this, _, _, cx| match &mut this.picked {
                    Some(picked) => {
                        if !picked.remove(&id) {
                            picked.insert(id);
                        }
                        cx.notify();
                    }
                    None => open(&this.arr, item.clone(), cx),
                }
            }))
            .into_any_element()
    }
}

fn open(arr: &Arr, item: QueueItem, cx: &mut App) {
    let arr = arr.clone();
    shell::sheet(
        move |_, cx| {
            let (says, ..) = state(&item);
            let facts = [
                fact("State", says, cx),
                fact("Release", item.title.clone(), cx),
                fact("Quality", quality_name(item.quality.as_ref()), cx),
                fact("Languages", language_names(&item.languages), cx),
                fact(
                    "Formats",
                    format::joined([
                        format_names(&item.custom_formats),
                        score(item.custom_format_score),
                    ]),
                    cx,
                ),
                fact("Size", format::bytes(item.size as i64), cx),
                fact("Protocol", crate::form::words(item.protocol.as_str()), cx),
                fact("Client", item.download_client.clone(), cx),
                fact("Indexer", item.indexer.clone(), cx),
                fact("Folder", item.output_path.clone(), cx),
                fact("Added", super::item::ago(&item.added), cx),
                fact("Messages", messages(&item).join("\n"), cx),
            ];
            let id = [item.movie_id, item.series_id, item.artist_id]
                .into_iter()
                .find(|id| *id > 0);
            let delayed = item.status == QueueState::Delay;
            let importable = matches!(item.status, QueueState::Completed | QueueState::Warning)
                && !item.download_id.is_empty();
            let (grab, import, about, removed) = (
                arr.clone(),
                arr.clone(),
                arr.clone(),
                (arr.clone(), item.clone()),
            );
            let (queue_id, download) = (item.id, item.download_id.clone());
            col()
                .child(sheet_title(subject(&item), cx))
                .children(facts.into_iter().flatten())
                .child(
                    line()
                        .flex_wrap()
                        .px(px(12.))
                        .pt(px(8.))
                        .justify_end()
                        .child(Button::text("remove", "Remove").danger(true).on_click(
                            move |_, _, cx| {
                                shell::close(cx);
                                remove_dialog(&removed.0, vec![removed.1.clone()], |_| {}, cx);
                            },
                        ))
                        .when(delayed, |this| {
                            this.child(Button::text("grab", "Download now").on_click(
                                move |_, _, cx| {
                                    shell::close(cx);
                                    Action::new(grab.grab_delayed(&[queue_id]))
                                        .done("Download started")
                                        .run(cx);
                                },
                            ))
                        })
                        .when(importable, |this| {
                            this.child(Button::text("import", "Import by hand").on_click(
                                move |_, _, cx| {
                                    shell::close(cx);
                                    open_page(
                                        &import,
                                        ArrPage::Import {
                                            folder: String::new(),
                                            download: download.clone(),
                                            item: None,
                                            season: None,
                                        },
                                        cx,
                                    );
                                },
                            ))
                        })
                        .when_some(id, |this, id| {
                            this.child(Button::text("open", "Open").on_click(move |_, _, cx| {
                                shell::close(cx);
                                open_item(&about, id, cx);
                            }))
                        }),
                )
                .into_any_element()
        },
        cx,
    );
}

/// Asks what happens to the downloads that leave the queue.
fn remove_dialog(
    arr: &Arr,
    items: Vec<QueueItem>,
    then: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    let state = cx.new(|_| QueueRemoval::default());
    let (arr, then) = (arr.clone(), Rc::new(then));
    let can_hand_over = items
        .iter()
        .all(|item| item.download_client_has_post_import_category);
    shell::dialog(
        move |_, cx| {
            let now = *state.read(cx);
            let option =
                |id: &'static str, label: &'static str, on: bool, change: fn(&mut QueueRemoval)| {
                    let state = state.clone();
                    Row::new(id, label)
                        .leading(div().m(px(-12.)).child(Checkbox::new("check", on, label)))
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| {
                                change(state);
                                cx.notify();
                            });
                        })
                };
            let options = col()
                .mx(px(-16.))
                .child(option(
                    "client",
                    "Remove it from the download client",
                    now.remove_from_client && !now.change_category,
                    |how| {
                        how.remove_from_client = !how.remove_from_client;
                        how.change_category = false;
                    },
                ))
                .when(can_hand_over, |this| {
                    this.child(option(
                        "category",
                        "Move it to the client's other category",
                        now.change_category,
                        |how| how.change_category = !how.change_category,
                    ))
                })
                .child(option(
                    "blocklist",
                    "Block this release",
                    now.blocklist,
                    |how| {
                        how.blocklist = !how.blocklist;
                    },
                ))
                .when(now.blocklist, |this| {
                    this.child(option(
                        "search",
                        "Search for another one",
                        !now.skip_redownload,
                        |how| how.skip_redownload = !how.skip_redownload,
                    ))
                });
            let (arr, items, then) = (arr.clone(), items.clone(), then.clone());
            shell::dialog_frame(
                match items.len() {
                    1 => "Remove this download?".to_owned(),
                    count => format!("Remove {count} downloads?"),
                },
                options,
                [
                    Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                    Button::text("remove", "Remove")
                        .danger(true)
                        .on_click(move |_, _, cx| {
                            shell::close(cx);
                            let mut how = now;
                            if how.change_category {
                                how.remove_from_client = false;
                            }
                            let write = match &items[..] {
                                [one] => arr.remove_download(one, how),
                                all => {
                                    let ids: Vec<_> = all.iter().map(|item| item.id).collect();
                                    arr.remove_downloads(&ids, how)
                                }
                            };
                            let then = then.clone();
                            Action::new(write)
                                .done("Removed")
                                .then(move |_, cx| then(cx))
                                .run(cx);
                        }),
                ],
                cx,
            )
        },
        cx,
    );
}

impl Page for Queue {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.picked.take().is_some()
    }

    fn holds_back(&self, _: &App) -> bool {
        self.picked.is_some()
    }
}

impl Render for Queue {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = self.items.read(cx).first();
        let total = self.items.read(cx).total(cx);
        let page = match &self.picked {
            Some(picked) => {
                let chosen: Vec<_> = self
                    .rows
                    .iter()
                    .filter(|item| picked.contains(&item.id))
                    .cloned()
                    .collect();
                let none = chosen.is_empty();
                Scaffold::new(format!("{} selected", picked.len()))
                    .closes()
                    .action(
                        IconButton::new("all", Icon::SelectAll, "Select all").on_click(
                            cx.listener(|this, _, _, cx| {
                                let all = this.rows.iter().map(|item| item.id).collect();
                                this.picked = match this.picked.as_ref() == Some(&all) {
                                    true => Some(HashSet::new()),
                                    false => Some(all),
                                };
                                cx.notify();
                            }),
                        ),
                    )
                    .action(
                        IconButton::new("remove", Icon::Delete, "Remove")
                            .disabled(none)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let page = cx.weak_entity();
                                remove_dialog(
                                    &this.arr,
                                    chosen.clone(),
                                    move |cx| {
                                        page.update(cx, |this, cx| {
                                            this.picked = None;
                                            cx.notify();
                                        })
                                        .ok();
                                    },
                                    cx,
                                );
                            })),
                    )
            }
            None => {
                let (history, import) = (self.arr.clone(), self.arr.clone());
                Scaffold::new("Queue")
                    .subtitle(match total {
                        0 => String::new(),
                        total => format::count(total as usize, "download", "downloads"),
                    })
                    .action(
                        IconButton::new("import", Icon::DriveFileMove, "Import files").on_click(
                            move |_, _, cx| {
                                open_page(
                                    &import,
                                    ArrPage::Import {
                                        folder: String::new(),
                                        download: String::new(),
                                        item: None,
                                        season: None,
                                    },
                                    cx,
                                );
                            },
                        ),
                    )
                    .action(
                        IconButton::new("history", Icon::History, "History")
                            .on_click(move |_, _, cx| open_page(&history, ArrPage::History, cx)),
                    )
            }
        };
        let (rows, list, none) = (self.rows.clone(), &self.list, self.rows.is_empty());
        let entity = cx.entity();
        let body = load::view(
            &first,
            window,
            cx,
            |cx| skeleton_rows(Some((px(24.), px(24.))), cx).into_any_element(),
            |_, _, cx| {
                if none {
                    return empty(Icon::DownloadDone, "No downloads", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| match rows.get(row) {
                    Some(item) => entity.update(cx, |this, cx| this.row(item, cx)),
                    None => div().into_any_element(),
                })
                .into_any_element()
            },
        );
        let items = self.items.clone();
        let refreshing = first.read(cx).refreshing();
        let stale = first.read(cx).stale();
        page.body(
            col()
                .size_full()
                .children(stale.map(|text| stale_line(text, cx).flex_none()))
                .child(div().flex_1().min_h_0().child(pull::refreshable(
                    "queue",
                    refreshing,
                    self.list.at_top(),
                    move |_, cx| items.update(cx, |items, cx| items.refresh(cx)),
                    body,
                ))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::seconds;

    #[test]
    fn lengths_of_time_as_dotnet_writes_them() {
        assert_eq!(seconds("00:12:30"), Some(750));
        assert_eq!(seconds("1.02:03:04"), Some(93784));
        assert_eq!(seconds("00:00:05.1230000"), Some(5));
        assert_eq!(seconds(""), None);
        assert_eq!(seconds("soon"), None);
    }
}
