//! Which server may notify about what.

use gpui::prelude::*;
use gpui::{Context, ScrollHandle, Subscription, Task, Window, div};
use model::{Channel, Notice, NotificationChannels, Server, Settings};

use crate::hub::EventHub;
use crate::kit::{Button, Icon, IconButton, Row, Scaffold, Switch, col, form, line};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, action};

pub struct Notifications {
    /// `None` until Android answered.
    allowed: Option<bool>,
    asking: Option<Task<()>>,
    scroll: ScrollHandle,
    _watch: Subscription,
}

type Of = fn(&mut NotificationChannels) -> &mut bool;

const CHANNELS: [(&str, Of); 5] = [
    ("Grabbed", |channels| &mut channels.grab),
    ("Imported", |channels| &mut channels.import),
    ("Failed", |channels| &mut channels.fail),
    ("Health", |channels| &mut channels.health),
    ("Disk space", |channels| &mut channels.disk),
];

impl Notifications {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            allowed: None,
            asking: None,
            scroll: ScrollHandle::new(),
            // Coming back from Android's settings changes nothing the engine would tell, so each
            // event is a chance to look again.
            _watch: cx.observe(&EventHub::entity(cx), |this: &mut Self, _, cx| {
                this.permission(false, cx);
            }),
        };
        this.permission(false, cx);
        this
    }

    fn permission(&mut self, ask: bool, cx: &mut Context<Self>) {
        let platform = cx.global::<Services>().platform.clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            let allowed = platform.notification_permission(ask).await;
            this.update(cx, |this, cx| {
                this.allowed = Some(allowed);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn set_all(on: bool, cx: &mut gpui::App) {
        let settings = Settings {
            notifications: on,
            ..cx.global::<Services>().client.settings()
        };
        super::settings::save(settings, cx);
    }

    fn set(server: &Server, of: Of, on: bool, cx: &mut gpui::App) {
        let mut channels = server.notifications;
        *of(&mut channels) = on;
        let (client, id) = (cx.global::<Services>().client.clone(), server.id.clone());
        action::run(
            format!("channels {}", id.0),
            async move { client.set_channels(&id, channels).await },
            |answer, cx| {
                if let Err(error) = answer {
                    shell::toast(error.to_string(), cx);
                }
            },
            cx,
        );
    }
}

impl Page for Notifications {}

impl Render for Notifications {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let services = cx.global::<Services>().clone();
        let on = services.client.settings().notifications;
        let refused = self.allowed == Some(false);
        let servers: Vec<Server> = EventHub::entity(cx).read(cx).servers().cloned().collect();
        let color = cx.scheme().primary;
        let page = col()
            .child(
                Row::new("all", "Notifications")
                    .strong()
                    .trailing(
                        Switch::new("all-switch", on, "Notifications")
                            .on_change(|on: &bool, _, cx| Self::set_all(*on, cx)),
                    )
                    .on_click(move |_, _, cx| Self::set_all(!on, cx)),
            )
            .when(refused, |this| {
                this.child(
                    Row::new("refused", "Android blocks them for this app")
                        .icon(Icon::Warning, cx)
                        .trailing(
                            Button::text("allow", "Allow")
                                .on_click(cx.listener(|this, _, _, cx| this.permission(true, cx))),
                        ),
                )
            })
            .children(servers.into_iter().enumerate().map(|(place, server)| {
                let name = server.name.clone();
                col()
                    .id(("server", place))
                    .child(
                        line()
                            .items_end()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(crate::kit::group_header(name.clone(), cx)),
                            )
                            .child(
                                IconButton::new("preview", Icon::PlayArrow, "Send a sample")
                                    .color(color)
                                    .disabled(!on || refused)
                                    .on_click(move |_, _, cx| {
                                        cx.global::<Services>().platform.notify(Notice {
                                            key: "preview".to_owned(),
                                            channel: Channel::Grab,
                                            group: name.clone(),
                                            title: name.clone(),
                                            body: "Notifications look like this".to_owned(),
                                            link: String::new(),
                                        });
                                    }),
                            ),
                    )
                    .children(
                        CHANNELS
                            .into_iter()
                            .enumerate()
                            .map(|(index, (label, of))| {
                                let mut channels = server.notifications;
                                let value = *of(&mut channels);
                                let (tapped, switched) = (server.clone(), server.clone());
                                Row::new(("channel", index), label)
                                    .disabled(!on)
                                    .trailing(
                                        Switch::new("switch", value, label)
                                            .disabled(!on)
                                            .on_change(move |on: &bool, _, cx| {
                                                Self::set(&switched, of, *on, cx)
                                            }),
                                    )
                                    .on_click(move |_, _, cx| Self::set(&tapped, of, !value, cx))
                            }),
                    )
            }));
        Scaffold::new("Notifications").body(form(
            "notifications",
            &self.scroll,
            [page.into_any_element()],
        ))
    }
}
