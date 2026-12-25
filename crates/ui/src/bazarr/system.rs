//! Settings and system of Bazarr. Its API changes no settings, so languages, profiles and
//! providers are read here, and tasks, jobs, backups and logs can be run and emptied.

use std::sync::Arc;

use api::bazarr::{
    Announcement, BazarrStatus, SubtitleBackup, SubtitleHealth, SubtitleJob, SubtitleLanguage,
    SubtitleLogEntry, SubtitleProfile, SubtitleProvider, SubtitleTask,
};
use api::{Arr, List, bazarr};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, ScrollHandle, Subscription, Window, px};

use super::listing::{ListPage, Listing};
use super::{Page, local_when, mark, pill, when};
use crate::action::{self, Action};
use crate::kit::{
    Icon, IconButton, Row, Scaffold, form, group_header, line, linear_progress, pull,
    skeleton_rows, spinner, stale_line,
};
use crate::load::{self, Remote};
use crate::route::Route;
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{Services, format};

pub(super) struct Settings {
    pub arr: Arr,
}

impl shell::Page for Settings {}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = window.use_keyed_state("scroll", cx, |_, _| ScrollHandle::new());
        let scroll = scroll.read(cx).clone();
        let mut rows = Vec::new();
        for (title, pages) in [
            (
                "Settings",
                vec![
                    (Icon::Language, "Languages", Page::Languages),
                    (Icon::Translate, "Language profiles", Page::Profiles),
                    (Icon::Dns, "Providers", Page::Providers),
                ],
            ),
            (
                "System",
                vec![
                    (Icon::Info, "Status", Page::Status),
                    (Icon::Schedule, "Tasks", Page::Tasks),
                    (Icon::HourglassEmpty, "Jobs", Page::Jobs),
                    (Icon::Save, "Backups", Page::Backups),
                    (Icon::Description, "Logs", Page::Logs),
                ],
            ),
        ] {
            rows.push(group_header(title, cx).into_any_element());
            for (icon, name, page) in pages {
                let route = Route::Bazarr {
                    server: self.arr.id.clone(),
                    page,
                };
                rows.push(
                    Row::new(name, name)
                        .icon(icon, cx)
                        .on_click(move |_, _, cx| shell::open(route.clone(), cx))
                        .into_any_element(),
                );
            }
        }
        let test = bazarr::test_webhook(&self.arr);
        rows.push(group_header("Notifications", cx).into_any_element());
        rows.push(
            Row::new("webhook", "Test the webhook")
                .icon(Icon::Notifications, cx)
                .on_click(move |_, _, cx| Action::new(test.clone()).done("Sent").run(cx))
                .into_any_element(),
        );
        Scaffold::new("Settings").body(form("settings", &scroll, rows))
    }
}

pub(super) fn languages(
    arr: Arr,
    cx: &mut Context<ListPage<SubtitleLanguage>>,
) -> ListPage<SubtitleLanguage> {
    let list = Listing::whole(
        "languages",
        bazarr::languages(&arr),
        |all| {
            // Those in use first. The rest is every language there is.
            let (mut on, off): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|language| language.enabled);
            on.extend(off);
            on
        },
        (Icon::Language, "No languages"),
        |language, _, cx| {
            Row::new(
                gpui::ElementId::Name(language.code2.clone().into()),
                language.name.clone(),
            )
            .line(language.code2.clone())
            .when(language.enabled, |row| {
                row.trailing(mark(Icon::Check.sized(px(24.), cx.scheme().primary)))
            })
            .into_any_element()
        },
        cx,
    );
    list.update(cx, |list, cx| {
        list.arrange(
            Arc::new(|languages| {
                let on = languages
                    .iter()
                    .take_while(|language| language.enabled)
                    .count();
                vec![
                    ("In use".to_owned(), (0..on).collect()),
                    ("Not in use".to_owned(), (on..languages.len()).collect()),
                ]
            }),
            cx,
        );
    });
    ListPage::new("Languages", list, cx)
}

pub(super) fn profiles(
    arr: Arr,
    cx: &mut Context<ListPage<SubtitleProfile>>,
) -> ListPage<SubtitleProfile> {
    let list = Listing::whole(
        "profiles",
        bazarr::profiles(&arr),
        |all| all.items,
        (Icon::Translate, "No profiles"),
        |profile, _, _| {
            let yes = |word: &str| word.eq_ignore_ascii_case("true");
            let languages: Vec<String> = profile
                .items
                .iter()
                .map(|rule| {
                    let name = super::short(&rule.language, yes(&rule.hi), yes(&rule.forced));
                    // Bazarr stops looking once it has this one.
                    match profile.cutoff == Some(rule.id) {
                        true => format!("{name} (enough)"),
                        false => name,
                    }
                })
                .collect();
            let mut row = Row::new(
                ("profile", profile.profile_id as usize),
                profile.name.clone(),
            )
            .line(languages.join(", "));
            for (name, words) in [
                ("Must contain", &profile.must_contain),
                ("Must not contain", &profile.must_not_contain),
            ] {
                if !words.is_empty() {
                    row = row.line(format!("{name}: {}", words.join(", ")));
                }
            }
            row.into_any_element()
        },
        cx,
    );
    ListPage::new("Language profiles", list, cx)
}

pub(super) fn providers(
    arr: Arr,
    cx: &mut Context<ListPage<SubtitleProvider>>,
) -> ListPage<SubtitleProvider> {
    let list = Listing::whole(
        "providers",
        bazarr::providers(&arr),
        |all| all.items,
        (Icon::Dns, "No providers"),
        |provider, _, cx| {
            let good = provider.status.eq_ignore_ascii_case("good");
            let row = Row::new(
                gpui::ElementId::Name(provider.name.clone().into()),
                provider.name.clone(),
            );
            match good {
                true => row
                    .line("Works")
                    .trailing(mark(Icon::CheckCircle.sized(px(20.), healthy()))),
                false => row
                    .colored_line(provider.status.clone(), cx.scheme().error)
                    .line(match provider.retry.as_str() {
                        "" | "-" => String::new(),
                        retry => format!("Next try: {retry}"),
                    })
                    .trailing(mark(Icon::Warning.sized(px(20.), cx.scheme().error))),
            }
            .into_any_element()
        },
        cx,
    );
    ListPage::new("Providers", list, cx).actions(move |_, _| {
        let write = bazarr::reset_providers(&arr);
        vec![
            IconButton::new("reset", Icon::RestartAlt, "Try paused providers again")
                .on_click(move |_, _, cx| Action::new(write.clone()).done("Reset").run(cx))
                .into_any_element(),
        ]
    })
}

pub(super) fn tasks(arr: Arr, cx: &mut Context<ListPage<SubtitleTask>>) -> ListPage<SubtitleTask> {
    let list = Listing::whole(
        "tasks",
        bazarr::tasks(&arr),
        |all| all.items,
        (Icon::Schedule, "No tasks"),
        move |task, _, cx| {
            let key = format!("task {}", task.job_id);
            let busy = task.job_running || action::running(&key, cx);
            let write = bazarr::run_task(&arr, task);
            let button: AnyElement = match busy {
                true => line()
                    .size(px(48.))
                    .justify_center()
                    .child(spinner(px(24.), cx.scheme().primary))
                    .into_any_element(),
                false => IconButton::new("run", Icon::PlayArrow, "Run now")
                    .on_click(move |_, _, cx| {
                        Action::new(write.clone())
                            .key(key.clone())
                            .done("Started")
                            .run(cx);
                    })
                    .into_any_element(),
            };
            Row::new(
                gpui::ElementId::Name(task.job_id.clone().into()),
                task.name.clone(),
            )
            .line(format::joined([
                task.interval.clone(),
                match task.next_run_in.is_empty() {
                    true => String::new(),
                    false => format!("next {}", task.next_run_in),
                },
            ]))
            .trailing(button)
            .into_any_element()
        },
        cx,
    );
    ListPage::new("Tasks", list, cx)
}

pub(super) fn jobs(arr: Arr, cx: &mut Context<ListPage<SubtitleJob>>) -> ListPage<SubtitleJob> {
    let (row_arr, bar_arr) = (arr.clone(), arr.clone());
    let list = Listing::whole(
        "jobs",
        bazarr::jobs(&arr),
        |all| all.items,
        (Icon::HourglassEmpty, "No jobs"),
        move |job, _, cx| job_row(&row_arr, job, cx),
        cx,
    );
    list.update(cx, |list, cx| {
        list.arrange(
            Arc::new(|jobs: &[&SubtitleJob]| {
                ["running", "pending", "failed", "completed"]
                    .into_iter()
                    .map(|status| {
                        let places = (0..jobs.len())
                            .filter(|place| {
                                jobs.get(*place).is_some_and(|job| job.status == status)
                            })
                            .collect();
                        (status.to_owned(), places)
                    })
                    .filter(|(_, places): &(String, Vec<usize>)| !places.is_empty())
                    .collect()
            }),
            cx,
        );
    });
    ListPage::new("Jobs", list, cx).actions(move |list, cx| {
        let counts: Vec<(&'static str, &'static str, usize)> = [
            ("pending", "Empty pending"),
            ("failed", "Empty failed"),
            ("completed", "Empty completed"),
        ]
        .into_iter()
        .map(|(queue, label)| {
            let list = list.read(cx);
            let count = list.items(cx).filter(|job| job.status == queue).count();
            (queue, label, count)
        })
        .collect();
        if counts.iter().all(|(_, _, count)| *count == 0) {
            return Vec::new();
        }
        let arr = bar_arr.clone();
        vec![
            IconButton::new("empty", Icon::DeleteSweep, "Empty")
                .on_click(move |event: &gpui::ClickEvent, _, cx| {
                    let items = counts
                        .iter()
                        .map(|(queue, label, count)| {
                            let write = bazarr::empty_jobs(&arr, queue);
                            MenuItem::new(format!("{label} ({count})"), move |_, cx| {
                                Action::new(write.clone()).done("Emptied").run(cx);
                            })
                            .disabled(*count == 0)
                        })
                        .collect();
                    shell::menu(event.position(), items, cx);
                })
                .into_any_element(),
        ]
    })
}

fn job_row(arr: &Arr, job: &SubtitleJob, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    let mut row = Row::new(("job", job.job_id as usize), job.job_name.clone());
    let time = when(&job.last_run_time);
    let detail = format::joined([job.progress_message.clone(), time]);
    if !detail.is_empty() {
        row = row.line(detail);
    }
    if job.status == "running" && job.is_progress && job.progress_max > 0 {
        let share = job.progress_value as f32 / job.progress_max as f32;
        row = row.below(linear_progress(Some(share.clamp(0., 1.)), cx));
    }
    if job.status == "failed" {
        row = row.icon(Icon::ErrorOutline, cx);
    }
    let item = |label: &'static str, icon: Icon, action: &'static str| {
        let write = bazarr::job_action(arr, job.job_id, action);
        (label, icon, write)
    };
    let mut actions = Vec::new();
    match job.status.as_str() {
        "pending" => actions.extend([
            item("Start now", Icon::PlayArrow, "force_start"),
            item("Move to the top", Icon::ArrowUpward, "move_top"),
            item("Move to the bottom", Icon::ArrowDownward, "move_bottom"),
        ]),
        "running" if job.is_cancellable => {
            actions.push(item("Cancel", Icon::Close, "cancel"));
        }
        _ => {}
    }
    if job.status != "running" {
        actions.push(("Delete", Icon::Delete, bazarr::delete_job(arr, job.job_id)));
    }
    if actions.is_empty() {
        return row
            .trailing(mark(pill(
                "Running",
                scheme.primary_container,
                scheme.on_primary_container,
            )))
            .into_any_element();
    }
    row.trailing(
        IconButton::new("job-more", Icon::MoreVert, "More").on_click(
            move |event: &gpui::ClickEvent, _, cx| {
                let items = actions
                    .iter()
                    .map(|(label, icon, write)| {
                        let write = write.clone();
                        MenuItem::new(*label, move |_, cx| Action::new(write.clone()).run(cx))
                            .icon(*icon)
                    })
                    .collect();
                shell::menu(event.position(), items, cx);
            },
        ),
    )
    .into_any_element()
}

pub(super) fn backups(
    arr: Arr,
    cx: &mut Context<ListPage<SubtitleBackup>>,
) -> ListPage<SubtitleBackup> {
    let create = arr.clone();
    let list = Listing::whole(
        "backups",
        bazarr::backups(&arr),
        |all| all.items,
        (Icon::Save, "No backups"),
        move |backup, _, cx| {
            let (restore, delete) = (
                bazarr::restore_backup(&arr, backup),
                bazarr::delete_backup(&arr, backup),
            );
            let name = backup.filename.clone();
            Row::new(
                gpui::ElementId::Name(backup.filename.clone().into()),
                backup.filename.clone(),
            )
            .icon(Icon::Save, cx)
            .line(format::joined([backup.date.clone(), backup.size.clone()]))
            .trailing(
                IconButton::new("backup-more", Icon::MoreVert, "More").on_click(
                    move |event: &gpui::ClickEvent, _, cx| {
                        let ask = |title: &'static str,
                                   text: String,
                                   label: &'static str,
                                   done: &'static str,
                                   write: model::Write| {
                            move |_: &mut Window, cx: &mut App| {
                                let write = write.clone();
                                shell::confirm(
                                    title,
                                    text.clone(),
                                    label,
                                    move |_, cx| Action::new(write.clone()).done(done).run(cx),
                                    cx,
                                );
                            }
                        };
                        let items = vec![
                            MenuItem::new(
                                "Restore",
                                ask(
                                    "Restore this backup?",
                                    format!("{name}\n\nBazarr replaces its settings and restarts."),
                                    "Restore",
                                    "Restoring",
                                    restore.clone(),
                                ),
                            )
                            .icon(Icon::Replay),
                            MenuItem::new(
                                "Delete",
                                ask(
                                    "Delete this backup?",
                                    name.clone(),
                                    "Delete",
                                    "Deleted",
                                    delete.clone(),
                                ),
                            )
                            .icon(Icon::Delete)
                            .danger(),
                        ];
                        shell::menu(event.position(), items, cx);
                    },
                ),
            )
            .into_any_element()
        },
        cx,
    );
    ListPage::new("Backups", list, cx).actions(move |_, _| {
        let write = bazarr::create_backup(&create);
        vec![
            IconButton::new("create", Icon::Add, "Create a backup")
                .on_click(move |_, _, cx| Action::new(write.clone()).done("Created").run(cx))
                .into_any_element(),
        ]
    })
}

pub(super) fn logs(
    arr: Arr,
    cx: &mut Context<ListPage<SubtitleLogEntry>>,
) -> ListPage<SubtitleLogEntry> {
    let list = Listing::whole(
        "logs",
        bazarr::logs(&arr),
        |all| all.items,
        (Icon::Description, "The log is empty"),
        |entry, _, cx| {
            let scheme = cx.scheme();
            let kind = entry.kind.to_uppercase();
            let bad = matches!(kind.as_str(), "ERROR" | "CRITICAL");
            let (message, exception) = (entry.message.clone(), entry.exception.clone());
            let text = format::joined([kind, local_when(&entry.timestamp)]);
            let id = gpui::ElementId::Name(format!("{}{}", entry.timestamp.0, message).into());
            let row = Row::new(id, message.clone());
            match bad {
                true => row.colored_line(text, scheme.error),
                false => row.line(text),
            }
            .on_click(move |_, _, cx| {
                let text = match exception.is_empty() {
                    true => message.clone(),
                    false => format!("{message}\n\n{exception}"),
                };
                show_text("Log", text, cx);
            })
            .into_any_element()
        },
        cx,
    );
    ListPage::new("Logs", list, cx).actions(move |list, cx| {
        let filter = list.clone();
        let write = bazarr::rotate_logs(&arr);
        let any = list.read(cx).items(cx).next().is_some();
        let mut actions = vec![
            IconButton::new("filter", Icon::FilterList, "Filter")
                .on_click(move |event: &gpui::ClickEvent, _, cx| {
                    let items = [
                        ("All", ""),
                        ("Errors", "ERROR"),
                        ("Warnings", "WARNING"),
                        ("Information", "INFO"),
                    ]
                    .into_iter()
                    .map(|(label, kind)| {
                        let filter = filter.clone();
                        MenuItem::new(label, move |_, cx| {
                            filter.update(cx, |list, cx| {
                                list.arrange(
                                    Arc::new(move |entries: &[&SubtitleLogEntry]| {
                                        let places = (0..entries.len())
                                            .filter(|place| {
                                                entries.get(*place).is_some_and(|entry| {
                                                    kind.is_empty()
                                                        || entry.kind.eq_ignore_ascii_case(kind)
                                                })
                                            })
                                            .collect();
                                        vec![(String::new(), places)]
                                    }),
                                    cx,
                                );
                            });
                        })
                    })
                    .collect();
                    shell::menu(event.position(), items, cx);
                })
                .into_any_element(),
        ];
        if any {
            actions.push(
                IconButton::new("empty", Icon::DeleteSweep, "Empty the log")
                    .on_click(move |_, _, cx| {
                        let write = write.clone();
                        shell::confirm(
                            "Empty the log?",
                            "Bazarr starts a new log file.",
                            "Empty",
                            move |_, cx| Action::new(write.clone()).done("Emptied").run(cx),
                            cx,
                        );
                    })
                    .into_any_element(),
            );
        }
        actions
    })
}

/// Shows a long text with a button that copies it.
pub(crate) fn show_text(title: &'static str, text: String, cx: &mut App) {
    shell::dialog(
        move |_, cx| {
            let copied = text.clone();
            shell::dialog_frame(
                title,
                gpui::div().child(crate::kit::said("text", text.clone())),
                [
                    crate::kit::Button::text("copy", "Copy").on_click(move |_, _, cx| {
                        cx.global::<Services>().platform.copy(&copied, false);
                        shell::close(cx);
                    }),
                    crate::kit::Button::text("close", "Close")
                        .on_click(|_, _, cx| shell::close(cx)),
                ],
                cx,
            )
        },
        cx,
    );
}

pub(super) struct Status {
    arr: Arr,
    status: Entity<Remote<BazarrStatus>>,
    health: Entity<Remote<List<SubtitleHealth>>>,
    announcements: Entity<Remote<List<Announcement>>>,
    scroll: ScrollHandle,
    _watch: [Subscription; 3],
}

impl Status {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let status = Remote::new(bazarr::status(&arr), cx);
        let health = Remote::new(bazarr::health(&arr), cx);
        let announcements = Remote::new(bazarr::announcements(&arr), cx);
        Self {
            _watch: [
                cx.observe(&status, |_, _, cx| cx.notify()),
                cx.observe(&health, |_, _, cx| cx.notify()),
                cx.observe(&announcements, |_, _, cx| cx.notify()),
            ],
            arr,
            status,
            health,
            announcements,
            scroll: ScrollHandle::new(),
        }
    }
}

/// `bazarr_version` as "Bazarr version".
fn field_name(name: &str) -> String {
    let mut words = name.replace('_', " ");
    if let Some(first) = words.get(..1).map(str::to_uppercase) {
        words.replace_range(..1, &first);
    }
    words
}

fn field_text(name: &str, value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Number(seconds) if name.ends_with("_time") => seconds
            .as_f64()
            .and_then(|seconds| jiff::Timestamp::from_second(seconds as i64).ok())
            .map(format::ago)
            .unwrap_or_default(),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

impl shell::Page for Status {}

impl Render for Status {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (remote, scroll) = (self.status.clone(), self.scroll.clone());
        let stale = remote.read(cx).stale();
        let health = self.health.read(cx).value().cloned();
        let news = self.announcements.read(cx).value().cloned();
        let arr = self.arr.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            move |status, _, cx| {
                let mut rows: Vec<AnyElement> = Vec::new();
                rows.extend(stale.map(|text| stale_line(text, cx).into_any_element()));
                if let Some(health) = &health {
                    rows.push(group_header("Health", cx).into_any_element());
                    if health.is_empty() {
                        rows.push(
                            Row::new("healthy", "No problems")
                                .leading(Icon::CheckCircle.sized(px(24.), healthy()))
                                .into_any_element(),
                        );
                    }
                    rows.extend(health.iter().enumerate().map(|(place, health)| {
                        Row::new(("health", place), health.object.clone())
                            .leading(Icon::Warning.sized(px(24.), cx.scheme().error))
                            .line(health.issue.clone())
                            .into_any_element()
                    }));
                }
                if let Some(news) = news.as_ref().filter(|news| !news.is_empty()) {
                    rows.push(group_header("Announcements", cx).into_any_element());
                    for (place, item) in news.iter().enumerate() {
                        let write = bazarr::dismiss_announcement(&arr, item);
                        let link = item.link.clone();
                        let mut row = Row::new(("news", place), item.text.clone()).line(
                            match when(&item.timestamp) {
                                // Some versions send "2 months ago" in place of a time.
                                time if time.is_empty() => item.timestamp.0.clone(),
                                time => time,
                            },
                        );
                        if item.dismissible {
                            row = row.trailing(
                                IconButton::new("dismiss", Icon::Close, "Dismiss")
                                    .on_click(move |_, _, cx| Action::new(write.clone()).run(cx)),
                            );
                        }
                        if link.starts_with("http") {
                            row = row.on_click(move |_, _, cx| {
                                cx.global::<Services>().platform.open_external(&link);
                            });
                        }
                        rows.push(row.into_any_element());
                    }
                }
                rows.push(group_header("About", cx).into_any_element());
                rows.extend(status.data.iter().filter_map(|(name, value)| {
                    let text = field_text(name, value);
                    (!text.is_empty()).then(|| {
                        Row::new(gpui::ElementId::Name(name.clone().into()), field_name(name))
                            .line(text)
                            .into_any_element()
                    })
                }));
                form("status", &scroll, rows).into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let top = self.scroll.clone();
        let (health, news) = (self.health.clone(), self.announcements.clone());
        Scaffold::new("Status").body(pull::refreshable(
            "status-pull",
            refreshing,
            move || top.offset().y >= px(0.),
            move |_, cx| {
                load::refresh(&remote, cx);
                load::refresh(&health, cx);
                load::refresh(&news, cx);
            },
            body,
        ))
    }
}
