//! A search by hand: every release the indexers have, to choose from.

use std::rc::Rc;
use std::sync::Arc;

use api::{Arr, DownloadProtocol, Release};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Entity, Subscription, Window, div, px};

use super::Target;
use super::edit::fact;
use super::files::{format_names, language_names, quality_name, score};
use crate::action::{self, Action};
use crate::form::sheet_title;
use crate::kit::{
    Button, Chip, Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, Type as _, col,
    empty, line, linear_progress, skeleton_rows, spinner,
};
use crate::load::{self, Remote};
use crate::shell::{self, MenuItem, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, format};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Sort {
    /// The server's own order, best first.
    #[default]
    Best,
    Seeders,
    Size,
    Age,
    Score,
}

impl From<Target> for api::Wanted {
    fn from(target: Target) -> Self {
        match target {
            Target::Movie(id) => Self::Movie(id),
            Target::Episode(id) => Self::Episode(id),
            Target::Season(series, season) => Self::Season { series, season },
            Target::Album(artist, album) => Self::Album { artist, album },
            Target::Artist(id) => Self::Artist(id),
        }
    }
}

pub struct Releases {
    arr: Arr,
    title: String,
    releases: Entity<Remote<Vec<Release>>>,
    sort: Sort,
    /// Leaves out what the server would not take by itself.
    only_good: bool,
    protocol: Option<DownloadProtocol>,
    rows: Rc<Vec<usize>>,
    list: Sections,
    _watch: Subscription,
}

fn age(release: &Release) -> String {
    match release.age_minutes {
        minutes if minutes > 0. => format::duration((minutes * 60.) as i64),
        _ => match release.age {
            0 => "New".to_owned(),
            days => format::duration(days * 86400),
        },
    }
}

impl Releases {
    pub fn new(arr: Arr, target: Target, title: String, cx: &mut Context<Self>) -> Self {
        let releases = Remote::map(arr.releases(target.into()), |list| list.items, cx);
        let watch = cx.observe(&releases, |this: &mut Self, _, cx| this.arrange(cx));
        Self {
            arr,
            title,
            releases,
            sort: Sort::default(),
            only_good: false,
            protocol: None,
            rows: Rc::default(),
            list: Sections::default(),
            _watch: watch,
        }
    }

    /// A few hundred releases at most, so this may stay on this thread.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let releases = self.releases.read(cx).value().cloned().unwrap_or_default();
        let mut rows: Vec<usize> = (0..releases.len())
            .filter(|row| {
                let release = &releases[*row];
                (!self.only_good || !release.rejected)
                    && self
                        .protocol
                        .as_ref()
                        .is_none_or(|protocol| release.protocol == *protocol)
            })
            .collect();
        let at = |row: &usize| &releases[*row];
        match self.sort {
            Sort::Best => {}
            Sort::Seeders => {
                rows.sort_by_key(|row| std::cmp::Reverse(at(row).seeders.unwrap_or(-1)))
            }
            Sort::Size => rows.sort_by_key(|row| std::cmp::Reverse(at(row).size)),
            Sort::Age => rows.sort_by(|a, b| at(a).age_minutes.total_cmp(&at(b).age_minutes)),
            Sort::Score => {
                rows.sort_by_key(|row| std::cmp::Reverse(at(row).custom_format_score));
            }
        }
        self.list.set(vec![Section::new("", rows.len())]);
        self.rows = Rc::new(rows);
        cx.notify();
    }

    fn sort_menu(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let now = self.sort;
        let sorts = [
            ("Best first", Sort::Best),
            ("Seeders", Sort::Seeders),
            ("Size", Sort::Size),
            ("Age", Sort::Age),
            ("Score", Sort::Score),
        ];
        let items = sorts.into_iter().map(|(label, sort)| {
            let this = this.clone();
            MenuItem::new(label, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.sort = sort;
                    this.list.scroll_to_top();
                    this.arrange(cx);
                })
                .ok();
            })
            .checked(now == sort)
        });
        shell::menu(event.position(), items.collect(), cx);
    }

    fn row(&self, index: usize, release: &Release, cx: &App) -> AnyElement {
        let scheme = cx.scheme();
        let torrent = release.protocol == DownloadProtocol::Torrent;
        let peers = match (torrent, release.seeders) {
            (true, Some(seeders)) => format!("{seeders} seeders"),
            _ => String::new(),
        };
        let key = format!("grab {} {}", release.indexer_id, release.guid);
        let busy = action::running(&key, cx);
        let (arr, grabbed) = (self.arr.clone(), release.clone());
        let (opened, shown) = (self.arr.clone(), release.clone());
        Row::new(("release", index), release.title.clone())
            .line(format::joined([
                quality_name(release.quality.as_ref()),
                format::bytes(release.size),
                peers,
                age(release),
            ]))
            .line(format::joined([
                release.indexer.clone(),
                if torrent { "Torrent" } else { "Usenet" }.to_owned(),
                language_names(&release.languages),
                score(release.custom_format_score),
            ]))
            .when_some(release.rejections.first().cloned(), |row, reason| {
                row.colored_line(reason, scheme.error)
            })
            .trailing(match busy {
                true => div()
                    .p(px(12.))
                    .child(spinner(px(24.), scheme.primary))
                    .into_any_element(),
                false => IconButton::new("grab", Icon::Download, "Download")
                    .color(match release.rejected {
                        true => scheme.on_surface_variant,
                        false => scheme.primary,
                    })
                    .on_click(move |_, _, cx| grab(&arr, &grabbed, cx))
                    .into_any_element(),
            })
            .on_click(move |_, _, cx| open(&opened, shown.clone(), cx))
            .into_any_element()
    }
}

fn grab(arr: &Arr, release: &Release, cx: &mut App) {
    let send = {
        let (arr, release) = (arr.clone(), release.clone());
        move |cx: &mut App| {
            Action::new(arr.grab(&release))
                .key(format!("grab {} {}", release.indexer_id, release.guid))
                .done("Download started")
                .run(cx);
        }
    };
    if !release.rejected {
        return send(cx);
    }
    shell::confirm(
        "Download it anyway?",
        release.rejections.join("\n"),
        "Download",
        move |_, cx| send(cx),
        cx,
    );
}

fn open(arr: &Arr, release: Release, cx: &mut App) {
    let arr = arr.clone();
    shell::sheet(
        move |_, cx| {
            let peers = match (release.seeders, release.leechers) {
                (Some(seeders), Some(leechers)) => {
                    format!("{seeders} seeders, {leechers} leechers")
                }
                (Some(seeders), None) => format!("{seeders} seeders"),
                _ => String::new(),
            };
            let facts = [
                fact("Quality", quality_name(release.quality.as_ref()), cx),
                fact("Size", format::bytes(release.size), cx),
                fact("Age", age(&release), cx),
                fact("Peers", peers, cx),
                fact("Languages", language_names(&release.languages), cx),
                fact(
                    "Formats",
                    format::joined([
                        format_names(&release.custom_formats),
                        score(release.custom_format_score),
                    ]),
                    cx,
                ),
                fact("Group", release.release_group.clone(), cx),
                fact("Indexer", release.indexer.clone(), cx),
                fact("Rejected", release.rejections.join("\n"), cx),
            ];
            let (grabbed, link) = ((arr.clone(), release.clone()), release.info_url.clone());
            col()
                .child(sheet_title(release.title.clone(), cx))
                .children(facts.into_iter().flatten())
                .child(
                    line()
                        .px(px(12.))
                        .pt(px(8.))
                        .justify_end()
                        .when(link.starts_with("http"), |this| {
                            this.child(Button::text("web", "Web page").on_click(move |_, _, cx| {
                                cx.global::<Services>().platform.open_external(&link);
                            }))
                        })
                        .child(Button::text("grab", "Download").on_click(move |_, _, cx| {
                            shell::close(cx);
                            grab(&grabbed.0, &grabbed.1, cx);
                        })),
                )
                .into_any_element()
        },
        cx,
    );
}

impl Page for Releases {}

impl Render for Releases {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.releases.clone();
        let all: Arc<Vec<Release>> = remote.read(cx).value().cloned().unwrap_or_default();
        let loading = remote.read(cx).loading();
        let both = all
            .iter()
            .any(|release| release.protocol == DownloadProtocol::Usenet)
            && all
                .iter()
                .any(|release| release.protocol == DownloadProtocol::Torrent);
        let protocol = |label: &'static str, protocol: DownloadProtocol, cx: &mut Context<Self>| {
            let on = self.protocol.as_ref() == Some(&protocol);
            Chip::new(label, label)
                .selected(on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.protocol = (!on).then(|| protocol.clone());
                    this.arrange(cx);
                }))
        };
        let chips = line()
            .id("filters")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .child(
                Chip::new("good", "Approved")
                    .selected(self.only_good)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.only_good = !this.only_good;
                        this.arrange(cx);
                    })),
            )
            .when(both, |this| {
                this.child(protocol("Torrent", DownloadProtocol::Torrent, cx))
                    .child(protocol("Usenet", DownloadProtocol::Usenet, cx))
            });
        let (rows, list, entity) = (self.rows.clone(), &self.list, cx.entity());
        let color = cx.scheme().on_surface_variant;
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| {
                col()
                    .size_full()
                    .child(linear_progress(None, cx).flex_none())
                    .child(
                        div()
                            .p(px(16.))
                            .body_medium()
                            .text_color(color)
                            .child("Asking the indexers"),
                    )
                    .child(div().flex_1().min_h_0().child(skeleton_rows(None, cx)))
                    .into_any_element()
            },
            |all, _, cx| {
                if rows.is_empty() {
                    let text = if all.is_empty() {
                        "No release found"
                    } else {
                        "No match"
                    };
                    return empty(Icon::Search, text, cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let release = rows.get(row).and_then(|place| all.get(*place));
                    match release {
                        Some(release) => entity.read(cx).row(row, release, cx),
                        None => div().into_any_element(),
                    }
                })
                .into_any_element()
            },
        );
        let again = remote.clone();
        let count = self.rows.len();
        Scaffold::new(self.title.clone())
            .subtitle(match all.is_empty() {
                true => String::new(),
                false => format::count(count, "release", "releases"),
            })
            .action(
                IconButton::new("again", Icon::Refresh, "Search again")
                    .disabled(loading)
                    .on_click(move |_, _, cx| load::refresh(&again, cx)),
            )
            .action(
                IconButton::new("sort", Icon::Sort, "Sort").on_click(cx.listener(Self::sort_menu)),
            )
            .below_bar(chips)
            .body(
                col()
                    .size_full()
                    .when(loading && !all.is_empty(), |this| {
                        this.child(linear_progress(None, cx).flex_none())
                    })
                    .child(div().flex_1().min_h_0().child(body)),
            )
    }
}
