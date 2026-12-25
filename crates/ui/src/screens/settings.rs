//! The app's own settings.

use gpui::prelude::*;
use gpui::{App, Context, Entity, ScrollHandle, Subscription, Window, div, px};
use model::{Secret, Settings, ThemeSource};

use crate::hub::EventHub;
use crate::kit::{
    Button, Icon, Keyboard, Row, Scaffold, Switch, TextField, col, form, group_header,
};
use crate::route::Route;
use crate::shell::{self, MenuItem, Page};
use crate::{Services, action};

/// Keeps changed settings and shows an error if that fails.
pub(crate) fn save(settings: Settings, cx: &mut App) {
    let client = cx.global::<Services>().client.clone();
    action::run(
        "settings",
        async move { client.save_settings(settings, Secret::Keep).await },
        |answer, cx| {
            if let Err(error) = answer {
                shell::toast(error.to_string(), cx);
            }
        },
        cx,
    );
}

fn current(cx: &App) -> Settings {
    cx.global::<Services>().client.settings()
}

pub struct AppSettings {
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl AppSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            _watch: cx.observe(&EventHub::entity(cx), |_, _, cx| cx.notify()),
        }
    }

    /// The fingerprint comes first, both ways: who holds the phone may not turn the lock off, and
    /// a lock nobody can open must not go on.
    fn toggle_lock(&mut self, cx: &mut Context<Self>) {
        let platform = cx.global::<Services>().platform.clone();
        let reason = match current(cx).app_lock {
            true => "Turn the app lock off",
            false => "Turn the app lock on",
        };
        action::run(
            "lock",
            async move { Ok(platform.authenticate(reason).await) },
            |answer, cx| {
                if answer == Ok(true) {
                    let mut settings = current(cx);
                    settings.app_lock = !settings.app_lock;
                    save(settings, cx);
                }
            },
            cx,
        );
    }

    fn edit_address(&mut self, cx: &mut Context<Self>) {
        let address = current(cx).pocket_id_url.unwrap_or_default();
        let standard = super::login::pocket_id(cx);
        let field: Entity<TextField> = cx.new(|cx| {
            TextField::new("Address", cx)
                .value(address)
                .placeholder(standard)
                .keyboard(Keyboard::Plain)
                .autofocus()
        });
        shell::dialog(
            move |_, cx| {
                let typed = field.clone();
                shell::dialog_frame(
                    "Pocket ID",
                    field.clone(),
                    [
                        Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                        Button::text("save", "Save").on_click(move |_, _, cx| {
                            let text = typed.read(cx).trimmed().trim_end_matches('/').to_owned();
                            let fine = text.is_empty()
                                || url::Url::parse(&text).is_ok_and(|url| {
                                    matches!(url.scheme(), "http" | "https") && url.has_host()
                                });
                            if !fine {
                                typed.update(cx, |field, cx| {
                                    field.set_error(Some("Not an address"), cx);
                                });
                                return;
                            }
                            shell::close(cx);
                            save(
                                Settings {
                                    pocket_id_url: (!text.is_empty()).then_some(text),
                                    ..current(cx)
                                },
                                cx,
                            );
                        }),
                    ],
                    cx,
                )
            },
            cx,
        );
    }
}

impl Page for AppSettings {}

impl Render for AppSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current(cx);
        let waiting = cx.global::<Services>().client.queue().len();
        let theme = match settings.theme {
            ThemeSource::Homer => "Homer",
            ThemeSource::System => "Material You",
        };
        let arrow = |cx: &App| {
            div()
                .p(px(12.))
                .child(Icon::ChevronRight.view(cx))
                .into_any_element()
        };
        let go = |id: &'static str, title: &'static str, icon: Icon, route: Route, cx: &App| {
            Row::new(id, title)
                .icon(icon, cx)
                .trailing(arrow(cx))
                .on_click(move |_, _, cx| shell::open(route.clone(), cx))
        };
        let page = col()
            .child(group_header("Appearance", cx))
            .child(
                Row::new("theme", "Colors")
                    .line(theme)
                    .icon(Icon::Palette, cx)
                    .on_click(|event, _, cx| {
                        let now = current(cx).theme;
                        let choice = |label: &'static str, theme: ThemeSource| {
                            MenuItem::new(label, move |_, cx| {
                                save(
                                    Settings {
                                        theme,
                                        ..current(cx)
                                    },
                                    cx,
                                );
                            })
                            .checked(now == theme)
                        };
                        shell::menu(
                            event.position(),
                            vec![
                                choice("Homer", ThemeSource::Homer),
                                choice("Material You", ThemeSource::System),
                            ],
                            cx,
                        );
                    }),
            )
            .child(group_header("Servers", cx))
            .child(go("servers", "Servers", Icon::Dns, Route::Servers, cx))
            .child(go("proxy", "Proxy", Icon::VpnLock, Route::Proxy, cx))
            .child(go(
                "notifications",
                "Notifications",
                Icon::Notifications,
                Route::Notifications,
                cx,
            ))
            .child(
                go(
                    "pending",
                    "Pending changes",
                    Icon::CloudUpload,
                    Route::Pending,
                    cx,
                )
                .line(match waiting {
                    0 => String::new(),
                    count => format!("{count} waiting"),
                }),
            )
            .child(group_header("Security", cx))
            .child(
                Row::new("lock", "App lock")
                    .icon(Icon::Lock, cx)
                    .trailing(
                        Switch::new("lock-switch", settings.app_lock, "App lock")
                            .on_change(cx.listener(|this, _: &bool, _, cx| this.toggle_lock(cx))),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_lock(cx))),
            )
            .child(
                Row::new("pocket-id", "Pocket ID")
                    .line(super::login::pocket_id(cx))
                    .icon(Icon::Person, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.edit_address(cx))),
            );
        Scaffold::new("Settings").body(form("settings", &self.scroll, [page.into_any_element()]))
    }
}
