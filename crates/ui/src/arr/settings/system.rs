//! The server itself: how it is, what it does, its logs, backups and updates.

use std::rc::Rc;

use api::{
    AppUpdate, Arr, Backup, Command, CommandStatus, DatabaseType, DiskSpace, HealthIssue,
    HealthLevel, LogEntry, LogFile, Paging, ScheduledTask, SystemStatus,
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, ScrollHandle, SharedString, Subscription,
    UniformListScrollHandle, Window, div, px, uniform_list,
};

use super::lists::framed;
use super::{Page, open};
use crate::action::{self, Action};
use crate::arr::edit::fact;
use crate::arr::item::{ago, zoned};
use crate::form::{sheet_title, words};
use crate::format;
use crate::kit::{
    Button, Chip, Foot, Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, Type as _,
    col, empty, group_header, line, linear_progress, pull, skeleton_rows, stale_line, tabs,
};
use crate::load::{self, Paged, Remote};
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{Services, hub};

pub struct Status {
    status: Entity<Remote<SystemStatus>>,
    health: Entity<Remote<Vec<HealthIssue>>>,
    disks: Entity<Remote<Vec<DiskSpace>>>,
    name: SharedString,
    scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

impl Status {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let status = Remote::new(arr.status(), cx);
        let health = Remote::map(arr.health(), |list| list.items, cx);
        let disks = Remote::map(arr.disk_space(), |list| list.items, cx);
        let watch = vec![
            cx.observe(&status, |_, _, cx| cx.notify()),
            cx.observe(&health, |_, _, cx| cx.notify()),
            cx.observe(&disks, |_, _, cx| cx.notify()),
        ];
        Self {
            name: hub::server(&arr.id, cx)
                .map(|server| server.name)
                .unwrap_or_default()
                .into(),
            status,
            health,
            disks,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }
}

fn database(kind: &DatabaseType) -> String {
    match kind {
        DatabaseType::SqLite => "SQLite".to_owned(),
        other => words(other.as_str()),
    }
}

/// The checks of a server that found something.
pub fn health_rows(issues: &[HealthIssue], cx: &App) -> Vec<AnyElement> {
    let scheme = cx.scheme();
    if issues.is_empty() {
        return vec![
            Row::new("fine", "Everything is fine")
                .leading(Icon::CheckCircle.sized(px(24.), healthy()))
                .into_any_element(),
        ];
    }
    issues
        .iter()
        .enumerate()
        .map(|(index, issue)| {
            let (icon, color) = match issue.kind {
                HealthLevel::Error => (Icon::ErrorOutline, scheme.error),
                HealthLevel::Warning => (Icon::Warning, scheme.tertiary),
                _ => (Icon::Info, scheme.on_surface_variant),
            };
            let row = Row::new(("issue", index), issue.message.clone())
                .leading(icon.sized(px(24.), color));
            match issue.wiki_url.starts_with("http") {
                true => {
                    let url = issue.wiki_url.clone();
                    row.on_click(move |_, _, cx| {
                        cx.global::<Services>().platform.open_external(&url);
                    })
                }
                false => row,
            }
            .into_any_element()
        })
        .collect()
}

impl shell::Page for Status {}

impl Render for Status {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.status.clone();
        let (health, disks) = (
            self.health.read(cx).value().cloned(),
            self.disks.read(cx).value().cloned().unwrap_or_default(),
        );
        let scroll = self.scroll.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |status, _, cx| {
                let since = zoned(&status.start_time)
                    .map(|time| {
                        let now = format::now().timestamp().as_second();
                        format::duration(now - time.timestamp().as_second())
                    })
                    .unwrap_or_default();
                let facts = [
                    fact("Version", status.version.clone(), cx),
                    fact(
                        "Package",
                        format::joined([
                            status.package_version.clone(),
                            status.package_author.clone(),
                        ]),
                        cx,
                    ),
                    fact("Branch", status.branch.clone(), cx),
                    fact("Running for", since, cx),
                    fact(
                        "System",
                        format!("{} {}", status.os_name, status.os_version),
                        cx,
                    ),
                    fact("Docker", if status.is_docker { "Yes" } else { "No" }, cx),
                    fact(".NET", status.runtime_version.clone(), cx),
                    fact(
                        "Database",
                        format!(
                            "{} {}",
                            database(&status.database_type),
                            status.database_version
                        ),
                        cx,
                    ),
                    fact("Data folder", status.app_data.clone(), cx),
                ];
                div()
                    .id("status")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        col()
                            .child(group_header("Health", cx))
                            .children(health.iter().flat_map(|issues| health_rows(issues, cx)))
                            .when(!disks.is_empty(), |this| {
                                this.child(group_header("Disks", cx))
                            })
                            .children(disks.iter().enumerate().map(|(index, disk)| {
                                let used = match disk.total_space {
                                    0 => 0.,
                                    total => (total - disk.free_space) as f32 / total as f32,
                                };
                                Row::new(("disk", index), disk.path.clone())
                                    .icon(Icon::Storage, cx)
                                    .line(format!(
                                        "{} free of {}",
                                        format::bytes(disk.free_space),
                                        format::bytes(disk.total_space)
                                    ))
                                    .below(div().pt(px(6.)).child(linear_progress(Some(used), cx)))
                            }))
                            .child(group_header("About", cx))
                            .children(facts.into_iter().flatten())
                            .child(Foot),
                    )
                    .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let (scroll, health, disks) =
            (self.scroll.clone(), self.health.clone(), self.disks.clone());
        Scaffold::new("Status").subtitle(self.name.clone()).body(
            col()
                .size_full()
                .children(stale.map(|text| stale_line(text, cx).flex_none()))
                .child(div().flex_1().min_h_0().child(pull::refreshable(
                    "status-pull",
                    refreshing,
                    move || scroll.offset().y >= px(0.),
                    move |_, cx| {
                        load::refresh(&remote, cx);
                        load::refresh(&health, cx);
                        load::refresh(&disks, cx);
                    },
                    body,
                ))),
        )
    }
}

// ---------------------------------------------------------------------------------------------

pub struct Tasks {
    arr: Arr,
    tasks: Entity<Remote<Vec<ScheduledTask>>>,
    commands: Entity<Remote<Vec<Command>>>,
    list: Sections,
    _watch: Vec<Subscription>,
}

impl Tasks {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let tasks = Remote::map(
            arr.tasks(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|task| format::folded(&task.name));
                all
            },
            cx,
        );
        let commands = Remote::map(
            arr.commands(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|command| std::cmp::Reverse(command.queued.seconds()));
                all.truncate(20);
                all
            },
            cx,
        );
        let watch = vec![
            cx.observe(&tasks, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&commands, |this: &mut Self, _, cx| this.arrange(cx)),
        ];
        Self {
            arr,
            tasks,
            commands,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let commands = self.commands.read(cx).value().map_or(0, |all| all.len());
        let tasks = self.tasks.read(cx).value().map_or(0, |all| all.len());
        self.list.set(vec![
            Section::new(if commands > 0 { "Now and before" } else { "" }, commands),
            Section::new(if tasks > 0 { "Scheduled" } else { "" }, tasks),
        ]);
        cx.notify();
    }
}

fn command_row(arr: &Arr, index: usize, command: &Command, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    use CommandStatus::*;
    let (icon, color) = match command.status {
        Queued => (Icon::Schedule, scheme.on_surface_variant),
        Started => (Icon::Sync, scheme.primary),
        Completed => (Icon::CheckCircle, healthy()),
        Failed | Aborted | Orphaned => (Icon::ErrorOutline, scheme.error),
        _ => (Icon::Block, scheme.on_surface_variant),
    };
    let waits = command.status == Queued;
    let (arr, id) = (arr.clone(), command.id);
    let name = match command.command_name.is_empty() {
        true => words(&command.name),
        false => command.command_name.clone(),
    };
    Row::new(("command", index), name)
        .line(format::joined([
            words(command.status.as_str()),
            ago(&command.queued),
        ]))
        .line(match command.status {
            Started | Failed => command.message.clone(),
            _ => String::new(),
        })
        .leading(icon.sized(px(24.), color))
        .when(waits, |row| {
            row.trailing(IconButton::new("cancel", Icon::Close, "Cancel").on_click(
                move |_, _, cx| {
                    Action::new(arr.cancel_command(id))
                        .done("Cancelled")
                        .run(cx);
                },
            ))
        })
        .into_any_element()
}

impl shell::Page for Tasks {}

impl Render for Tasks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.tasks.clone();
        let commands = self.commands.read(cx).value().cloned().unwrap_or_default();
        let (list, arr) = (&self.list, self.arr.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |tasks, _, _| {
                SectionList::new(list, move |section, row, _, cx| {
                    if section == 0 {
                        return match commands.get(row) {
                            Some(command) => command_row(&arr, row, command, cx),
                            None => div().into_any_element(),
                        };
                    }
                    let Some(task) = tasks.get(row) else {
                        return div().into_any_element();
                    };
                    let (arr, run) = (arr.clone(), task.clone());
                    let next = match task.interval {
                        0 => "Off".to_owned(),
                        _ => format!("Next {}", ago(&task.next_execution)),
                    };
                    Row::new(("task", row), task.name.clone())
                        .line(format::joined([
                            match task.interval {
                                0 => String::new(),
                                minutes => format!("Every {}", format::duration(minutes * 60)),
                            },
                            format!("Last {}", ago(&task.last_execution)),
                            next,
                        ]))
                        .trailing(
                            IconButton::new("run", Icon::PlayArrow, format!("Run {}", task.name))
                                .on_click(move |_, _, cx| {
                                    Action::new(arr.run_task(&run)).done("Started").run(cx);
                                }),
                        )
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let commands = self.commands.clone();
        Scaffold::new("Tasks").body(framed(
            "tasks",
            refreshing,
            stale,
            &self.list,
            move |cx| {
                load::refresh(&remote, cx);
                load::refresh(&commands, cx);
            },
            body,
            cx,
        ))
    }
}

// ---------------------------------------------------------------------------------------------

pub struct Logs {
    arr: Arr,
    files: bool,
    level: Option<&'static str>,
    entries: Entity<Paged<LogEntry>>,
    rows: Rc<Vec<LogEntry>>,
    list: Sections,
    all: Entity<Remote<Vec<(LogFile, bool)>>>,
    file_list: Sections,
    _watch: Vec<Subscription>,
}

impl Logs {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let entries = cx.new(|cx| Paged::new(Self::ask(&arr, None), cx));
        let all = Remote::map(
            arr.log_files(),
            |list| {
                list.into_iter()
                    .map(|file| (file, false))
                    .collect::<Vec<_>>()
            },
            cx,
        );
        let watch = vec![
            cx.observe(&entries, |this: &mut Self, entries, cx| {
                this.rows = Rc::new(entries.read(cx).rows(|entry| entry.id, cx));
                this.list.set(vec![Section::new("", this.rows.len())]);
                cx.notify();
            }),
            cx.observe(&all, |this: &mut Self, all, cx| {
                let count = all.read(cx).value().map_or(0, |all| all.len());
                this.file_list.set(vec![Section::new("", count)]);
                cx.notify();
            }),
        ];
        let list = Sections::default();
        let more = entries.downgrade();
        list.on_scroll_near_end(move |_, cx| {
            more.update(cx, |entries, cx| entries.more(cx)).ok();
        });
        Self {
            arr,
            files: false,
            level: None,
            entries,
            rows: Rc::default(),
            list,
            all,
            file_list: Sections::default(),
            _watch: watch,
        }
    }

    fn ask(
        arr: &Arr,
        level: Option<&'static str>,
    ) -> impl Fn(i64) -> model::Get<api::Page<LogEntry>> + 'static {
        let arr = arr.clone();
        move |page| arr.log(&Paging::first(50).page(page).sort("time", true), level)
    }

    fn entry(entry: LogEntry, cx: &mut App) {
        shell::sheet(
            move |_, cx| {
                let when = zoned(&entry.time)
                    .map(|time| format!("{} {}", format::date(time.date()), format::clock(&time)))
                    .unwrap_or_default();
                let text = format::joined([entry.message.clone(), entry.exception.clone()]);
                col()
                    .child(sheet_title(entry.logger.clone(), cx))
                    .children(fact("When", when, cx))
                    .children(fact("Level", words(&entry.level), cx))
                    .children(fact("Message", entry.message.clone(), cx))
                    .children(fact("Error", entry.exception.clone(), cx))
                    .child(line().px(px(12.)).justify_end().child(
                        Button::text("copy", "Copy").on_click(move |_, _, cx| {
                            cx.global::<Services>().platform.copy(&text, false);
                            shell::toast("Copied", cx);
                        }),
                    ))
                    .into_any_element()
            },
            cx,
        );
    }
}

impl shell::Page for Logs {}

impl Render for Logs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab_bar = tabs(
            "log-tabs",
            ["Events", "Files"],
            usize::from(self.files),
            cx.listener(|this, tab: &usize, _, cx| {
                this.files = *tab == 1;
                cx.notify();
            }),
            cx,
        );
        if self.files {
            let (remote, list, arr) = (self.all.clone(), &self.file_list, self.arr.clone());
            let body = load::view(
                &remote,
                window,
                cx,
                |cx| skeleton_rows(None, cx).into_any_element(),
                |all, _, cx| {
                    if all.is_empty() {
                        return empty(Icon::Description, "No log files", cx).into_any_element();
                    }
                    SectionList::new(list, move |_, row, _, cx| {
                        let Some((file, update)) = all.get(row) else {
                            return div().into_any_element();
                        };
                        let (arr, name, update) = (arr.clone(), file.filename.clone(), *update);
                        Row::new(("file", row), file.filename.clone())
                            .line(ago(&file.last_write_time))
                            .icon(Icon::Description, cx)
                            .on_click(move |_, _, cx| {
                                open(
                                    &arr,
                                    Page::LogFile {
                                        name: name.clone(),
                                        update,
                                    },
                                    cx,
                                );
                            })
                            .into_any_element()
                    })
                    .into_any_element()
                },
            );
            return Scaffold::new("Logs").below_bar(tab_bar).body(body);
        }
        let first = self.entries.read(cx).first();
        let (rows, list) = (self.rows.clone(), &self.list);
        let body = load::view(
            &first,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, cx| {
                if rows.is_empty() {
                    return empty(Icon::Description, "Nothing here", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(entry) = rows.get(row) else {
                        return div().into_any_element();
                    };
                    let scheme = cx.scheme();
                    let (icon, color) = match entry.level.to_lowercase().as_str() {
                        "error" | "fatal" => (Icon::ErrorOutline, scheme.error),
                        "warn" => (Icon::Warning, scheme.tertiary),
                        _ => (Icon::Info, scheme.on_surface_variant),
                    };
                    let tapped = entry.clone();
                    Row::new(("entry", row), entry.message.clone())
                        .line(format::joined([entry.logger.clone(), ago(&entry.time)]))
                        .leading(icon.sized(px(24.), color))
                        .on_click(move |_, _, cx| Self::entry(tapped.clone(), cx))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let levels = [("Warnings", "warn"), ("Errors", "error")];
        let chips = line()
            .gap(px(8.))
            .px(px(16.))
            .children(levels.into_iter().map(|(label, level)| {
                let on = self.level == Some(level);
                Chip::new(label, label)
                    .selected(on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.level = (!on).then_some(level);
                        let ask = Self::ask(&this.arr, this.level);
                        this.entries
                            .update(cx, |entries, cx| entries.restart(ask, cx));
                        this.list.scroll_to_top();
                    }))
            }));
        let entries = self.entries.clone();
        let refreshing = first.read(cx).refreshing();
        let stale = first.read(cx).stale();
        Scaffold::new("Logs")
            .below_bar(col().flex_none().child(tab_bar).child(chips))
            .body(framed(
                "logs",
                refreshing,
                stale,
                &self.list,
                move |cx| entries.update(cx, |entries, cx| entries.refresh(cx)),
                body,
                cx,
            ))
    }
}

/// The text of a log file. It can have tens of thousands of lines, and only those on screen are
/// drawn.
pub struct LogText {
    name: String,
    lines: Entity<Remote<Vec<SharedString>>>,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

impl LogText {
    pub fn new(arr: Arr, name: String, update: bool, cx: &mut Context<Self>) -> Self {
        let get = match update {
            true => arr.update_log_file(&name),
            false => arr.log_file(&name),
        };
        let lines = Remote::map(
            get,
            |text: String| {
                // Newest first, as in the list of events.
                text.lines()
                    .rev()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| SharedString::from(line.to_owned()))
                    .collect()
            },
            cx,
        );
        Self {
            name,
            _watch: cx.observe(&lines, |_, _, cx| cx.notify()),
            lines,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

impl shell::Page for LogText {}

impl Render for LogText {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (scroll, foot) = (self.scroll.clone(), cx.theme().foot.get());
        let remote = self.lines.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |lines, _, cx| {
                if lines.is_empty() {
                    return empty(Icon::Description, "This file is empty", cx).into_any_element();
                }
                uniform_list("log", lines.len(), move |range, _, cx| {
                    let scheme = cx.scheme();
                    range
                        .filter_map(|place| lines.get(place).map(|line| (place, line)))
                        .map(|(place, text)| {
                            let color = match text.as_ref() {
                                text if text.contains("|Error|") || text.contains("|Fatal|") => {
                                    scheme.error
                                }
                                text if text.contains("|Warn|") => scheme.tertiary,
                                _ => scheme.on_surface_variant,
                            };
                            let whole = text.clone();
                            div()
                                .id(place)
                                .w_full()
                                .px(px(16.))
                                .py(px(8.))
                                .body_small()
                                .truncate()
                                .text_color(color)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    let whole = whole.clone();
                                    shell::sheet(
                                        move |_, cx| {
                                            div()
                                                .p(px(16.))
                                                .body_medium()
                                                .text_color(cx.scheme().on_surface)
                                                .child(whole.clone())
                                                .into_any_element()
                                        },
                                        cx,
                                    );
                                })
                                .child(text.clone())
                        })
                        .collect()
                })
                .track_scroll(&scroll)
                .size_full()
                .pb(foot)
                .into_any_element()
            },
        );
        let copied = remote.clone();
        Scaffold::new(self.name.clone())
            .action(
                IconButton::new("refresh", Icon::Refresh, "Load again")
                    .on_click(move |_, _, cx| load::refresh(&remote, cx)),
            )
            .action(
                IconButton::new("copy", Icon::ContentCopy, "Copy all").on_click(move |_, _, cx| {
                    let lines = copied.read(cx).value().cloned().unwrap_or_default();
                    let text: Vec<_> = lines.iter().rev().map(|line| line.as_ref()).collect();
                    cx.global::<Services>()
                        .platform
                        .copy(&text.join("\n"), false);
                    shell::toast("Copied", cx);
                }),
            )
            .body(body)
    }
}

// ---------------------------------------------------------------------------------------------

pub struct Backups {
    arr: Arr,
    all: Entity<Remote<Vec<Backup>>>,
    list: Sections,
    _watch: Subscription,
}

impl Backups {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(
            arr.backups(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|backup| std::cmp::Reverse(backup.time.seconds()));
                all
            },
            cx,
        );
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            all,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn restore(arr: &Arr, backup: Backup, cx: &mut App) {
        let arr = arr.clone();
        shell::confirm(
            "Restore this backup?",
            format!("{} replaces everything the server has now.", backup.name),
            "Restore",
            move |_, cx| {
                let again = arr.clone();
                Action::new(arr.restore_backup(&backup))
                    .key("restore")
                    .then(move |_, cx| offer_restart(&again, cx))
                    .run(cx);
            },
            cx,
        );
    }

    fn upload(&mut self, cx: &mut Context<Self>) {
        let (platform, arr) = (cx.global::<Services>().platform.clone(), self.arr.clone());
        action::run(
            "pick backup",
            async move {
                Ok(platform
                    .pick_file(&["application/zip", "application/octet-stream"])
                    .await)
            },
            move |answer, cx| {
                let Ok(Some(path)) = answer else { return };
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                shell::confirm(
                    "Restore this file?",
                    format!("{name} replaces everything the server has now."),
                    "Restore",
                    move |_, cx| {
                        let again = arr.clone();
                        Action::new(arr.restore_backup_file(path.clone(), &name))
                            .key("restore")
                            .then(move |_, cx| offer_restart(&again, cx))
                            .run(cx);
                    },
                    cx,
                );
            },
            cx,
        );
    }
}

fn offer_restart(arr: &Arr, cx: &mut App) {
    let arr = arr.clone();
    shell::confirm(
        "Restart the server?",
        "The backup counts after a restart.",
        "Restart",
        move |_, cx| Action::new(arr.restart()).done("Restarting").run(cx),
        cx,
    );
}

impl shell::Page for Backups {}

impl Render for Backups {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr) = (&self.list, self.arr.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(Icon::CloudUpload, "No backups", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(backup) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let (arr, backup_row) = (arr.clone(), backup.clone());
                    let when = zoned(&backup.time)
                        .map(|time| {
                            format!("{} {}", format::date(time.date()), format::clock(&time))
                        })
                        .unwrap_or_default();
                    Row::new(("backup", backup.id as usize), when)
                        .line(format::joined([
                            words(backup.kind.as_str()),
                            format::bytes(backup.size),
                        ]))
                        .line(backup.name.clone())
                        .icon(Icon::Storage, cx)
                        .trailing(IconButton::new("more", Icon::MoreVert, "Options").on_click(
                            move |event, _, cx| {
                                let (restored, deleted) = (
                                    (arr.clone(), backup_row.clone()),
                                    (arr.clone(), backup_row.clone()),
                                );
                                shell::menu(
                                    event.position(),
                                    vec![
                                        MenuItem::new("Restore", move |_, cx| {
                                            Self::restore(&restored.0, restored.1.clone(), cx);
                                        })
                                        .icon(Icon::History),
                                        MenuItem::new("Delete", move |_, cx| {
                                            let (arr, backup) = deleted.clone();
                                            shell::confirm(
                                                "Delete this backup?",
                                                backup.name.clone(),
                                                "Delete",
                                                move |_, cx| {
                                                    Action::new(arr.delete_backup(&backup))
                                                        .done("Deleted")
                                                        .run(cx);
                                                },
                                                cx,
                                            );
                                        })
                                        .icon(Icon::Delete)
                                        .danger(),
                                    ],
                                    cx,
                                );
                            },
                        ))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let arr = self.arr.clone();
        Scaffold::new("Backups")
            .action(
                IconButton::new("upload", Icon::Upload, "Restore a file")
                    .on_click(cx.listener(|this, _, _, cx| this.upload(cx))),
            )
            .action(
                IconButton::new("new", Icon::Add, "Back up now").on_click(move |_, _, cx| {
                    Action::new(arr.create_backup())
                        .done("Backup started")
                        .run(cx);
                }),
            )
            .body(framed(
                "backups",
                refreshing,
                stale,
                &self.list,
                move |cx| load::refresh(&remote, cx),
                body,
                cx,
            ))
    }
}

// ---------------------------------------------------------------------------------------------

pub struct Updates {
    arr: Arr,
    all: Entity<Remote<Vec<AppUpdate>>>,
    list: Sections,
    _watch: Subscription,
}

impl Updates {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(arr.updates(), |list| list.items, cx);
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            all,
            list: Sections::default(),
            _watch: watch,
        }
    }
}

impl shell::Page for Updates {}

impl Render for Updates {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr) = (&self.list, self.arr.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(Icon::CheckCircle, "Up to date", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(update) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let scheme = cx.scheme();
                    let changes = update.changes.clone().unwrap_or_default();
                    let install = update.installable && update.latest && !update.installed;
                    let arr = arr.clone();
                    let part = |title: &'static str, lines: Vec<String>| {
                        (!lines.is_empty()).then(|| {
                            col()
                                .pt(px(4.))
                                .child(div().label_medium().text_color(scheme.primary).child(title))
                                .children(lines.into_iter().map(|text| {
                                    div()
                                        .body_medium()
                                        .text_color(scheme.on_surface_variant)
                                        .child(text)
                                }))
                        })
                    };
                    col()
                        .id(("update", row))
                        .w_full()
                        .px(px(16.))
                        .py(px(12.))
                        .child(
                            line()
                                .justify_between()
                                .child(
                                    div()
                                        .title_medium()
                                        .text_color(scheme.on_surface)
                                        .child(update.version.clone()),
                                )
                                .child(match (update.installed, install) {
                                    (true, _) => div()
                                        .label_large()
                                        .text_color(healthy())
                                        .child("Installed")
                                        .into_any_element(),
                                    (_, true) => Button::tonal("install", "Install")
                                        .on_click(move |_, _, cx| {
                                            Action::new(arr.install_update())
                                                .done("Update started")
                                                .run(cx);
                                        })
                                        .into_any_element(),
                                    _ => div().into_any_element(),
                                }),
                        )
                        .child(
                            div()
                                .body_small()
                                .text_color(scheme.on_surface_variant)
                                .child(ago(&update.release_date)),
                        )
                        .children(part("New", changes.new))
                        .children(part("Fixed", changes.fixed))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        Scaffold::new("Updates").body(framed(
            "updates",
            refreshing,
            stale,
            &self.list,
            move |cx| load::refresh(&remote, cx),
            body,
            cx,
        ))
    }
}
