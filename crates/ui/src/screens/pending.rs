//! Changes that wait for a connection, and those that failed.

use gpui::prelude::*;
use gpui::{App, Context, Subscription, Window};
use model::QueuedWrite;

use crate::hub::{self, EventHub};
use crate::kit::{Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, empty, line};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, action, format};

pub struct Pending {
    list: Sections,
    _watch: Subscription,
}

impl Pending {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            list: Sections::default(),
            _watch: cx.observe(&EventHub::entity(cx), |this: &mut Self, _, cx| {
                this.read(cx)
            }),
        };
        this.read(cx);
        this
    }

    fn split(cx: &App) -> (Vec<QueuedWrite>, Vec<QueuedWrite>) {
        cx.global::<Services>()
            .client
            .queue()
            .into_iter()
            .partition(|write| !write.failed)
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let (waiting, failed) = Self::split(cx);
        self.list.set(vec![
            Section::new(
                if waiting.is_empty() { "" } else { "Waiting" },
                waiting.len(),
            ),
            Section::new(if failed.is_empty() { "" } else { "Failed" }, failed.len()),
        ]);
        cx.notify();
    }

    fn retry(id: Option<String>, cx: &mut App) {
        let client = cx.global::<Services>().client.clone();
        action::run(
            format!("retry {}", id.as_deref().unwrap_or("all")),
            async move { client.retry(id.as_deref()).await },
            |answer, cx| {
                if let Err(error) = answer {
                    shell::toast(error.to_string(), cx);
                }
            },
            cx,
        );
    }

    fn discard(write: &QueuedWrite, cx: &mut App) {
        let id = write.id.clone();
        shell::confirm(
            "Discard this change?",
            write.description.clone(),
            "Discard",
            move |_, cx| {
                let (client, id) = (cx.global::<Services>().client.clone(), id.clone());
                action::run(
                    format!("discard {id}"),
                    async move { client.discard(&id).await },
                    |answer, cx| {
                        if let Err(error) = answer {
                            shell::toast(error.to_string(), cx);
                        }
                    },
                    cx,
                );
            },
            cx,
        );
    }
}

impl Page for Pending {}

impl Render for Pending {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (waiting, failed) = Self::split(cx);
        let any = !waiting.is_empty() || !failed.is_empty();
        let page = Scaffold::new("Pending changes").actions(any.then(|| {
            IconButton::new("retry-all", Icon::Sync, "Send all now")
                .disabled(action::running("retry all", cx))
                .on_click(|_, _, cx| Self::retry(None, cx))
                .into_any_element()
        }));
        if !any {
            return page.body(empty(Icon::CheckCircle, "Nothing waits", cx));
        }
        let groups = [waiting, failed];
        page.body(SectionList::new(&self.list, move |group, row, _, cx| {
            let Some(write) = groups.get(group).and_then(|group| group.get(row)) else {
                return gpui::Empty.into_any_element();
            };
            let server = hub::server(&write.server, cx).map(|server| server.name);
            let (retried, discarded) = (write.id.clone(), write.clone());
            let busy = action::running(&format!("retry {}", write.id), cx);
            Row::new(("write", row), write.description.clone())
                .line(format::joined([
                    server.unwrap_or_default(),
                    format::system_ago(write.queued_at),
                    match write.attempts {
                        0 => String::new(),
                        tries => format::count(tries as usize, "try", "tries"),
                    },
                ]))
                .when_some(write.last_error.clone(), |row, error| {
                    row.colored_line(error, cx.scheme().error)
                })
                .trailing(
                    line()
                        .child(
                            IconButton::new("retry", Icon::Refresh, "Send now")
                                .disabled(busy)
                                .on_click(move |_, _, cx| Self::retry(Some(retried.clone()), cx)),
                        )
                        .child(
                            IconButton::new("discard", Icon::Delete, "Discard")
                                .on_click(move |_, _, cx| Self::discard(&discarded, cx)),
                        ),
                )
                .into_any_element()
        }))
    }
}
