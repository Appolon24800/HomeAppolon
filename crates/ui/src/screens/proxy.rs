//! The proxy every server uses unless it has its own.

use gpui::prelude::*;
use gpui::{Context, Entity, ScrollHandle, Subscription, Window, div, px};
use model::{Proxy, Secret, Settings};

use crate::hub::EventHub;
use crate::kit::{
    Button, Chip, FieldEvent, Icon, Keyboard, Row, Scaffold, TextField, col, form, group_header,
    line,
};
use crate::route::Route;
use crate::shell::{self, Page};
use crate::{Services, action};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Direct,
    Http,
    Socks,
    Orbot,
}

/// The fields of a proxy, for the page of the global one and for a server's own.
pub(crate) struct ProxyForm {
    kind: Kind,
    host: Entity<TextField>,
    port: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    _watch: Vec<Subscription>,
}

/// A fingerprint as 64 lowercase digits, however it was written.
pub(crate) fn fingerprint(text: &str) -> Option<String> {
    let digits: String = text
        .chars()
        .filter(|letter| !matches!(letter, ':' | '-') && !letter.is_whitespace())
        .map(|letter| letter.to_ascii_lowercase())
        .collect();
    (digits.len() == 64 && digits.chars().all(|digit| digit.is_ascii_hexdigit())).then_some(digits)
}

impl ProxyForm {
    pub(crate) fn new(proxy: Proxy, cx: &mut Context<Self>) -> Self {
        let kind = match &proxy {
            Proxy::Direct => Kind::Direct,
            Proxy::Http { .. } => Kind::Http,
            Proxy::Socks5 { .. } => Kind::Socks,
            Proxy::Orbot => Kind::Orbot,
        };
        let (host, port, user) = match proxy {
            Proxy::Http { host, port, user } | Proxy::Socks5 { host, port, user } => {
                (host, port.to_string(), user.unwrap_or_default())
            }
            _ => Default::default(),
        };
        let had_password = !user.is_empty();
        let host = cx.new(|cx| {
            TextField::new("Host", cx)
                .value(host)
                .keyboard(Keyboard::Plain)
        });
        let port = cx.new(|cx| {
            TextField::new("Port", cx)
                .value(port)
                .keyboard(Keyboard::Number)
        });
        let user = cx.new(|cx| {
            TextField::new("User name", cx)
                .value(user)
                .keyboard(Keyboard::Plain)
        });
        let password = cx.new(|cx| {
            let field = TextField::new("Password", cx).secret();
            if had_password {
                field.placeholder("Unchanged")
            } else {
                field
            }
        });
        let watch = [&host, &port, &user, &password]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |_, _, event, cx| {
                    if *event == FieldEvent::Changed {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            kind,
            host,
            port,
            user,
            password,
            _watch: watch,
        }
    }

    /// What the form says, or `None` after marking what is wrong.
    pub(crate) fn read_form(&mut self, cx: &mut Context<Self>) -> Option<(Proxy, Secret)> {
        match self.kind {
            Kind::Direct => return Some((Proxy::Direct, Secret::Clear)),
            Kind::Orbot => return Some((Proxy::Orbot, Secret::Clear)),
            Kind::Http | Kind::Socks => {}
        }
        let host = self.host.read(cx).trimmed().to_owned();
        let port = self
            .port
            .read(cx)
            .trimmed()
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0);
        let user = self.user.read(cx).trimmed().to_owned();
        let password = self.password.read(cx).text().to_owned();
        let bad_host = host.is_empty() || host.contains(['/', ' ']);
        if bad_host {
            self.host.update(cx, |field, cx| {
                field.set_error(Some("A name or address"), cx)
            });
        }
        if port.is_none() {
            self.port
                .update(cx, |field, cx| field.set_error(Some("1 to 65535"), cx));
        }
        let half = user.is_empty() && !password.is_empty();
        if half {
            self.user
                .update(cx, |field, cx| field.set_error(Some("Needed"), cx));
        }
        if bad_host || half {
            return None;
        }
        let port = port?;
        let secret = match (user.is_empty(), password.is_empty()) {
            (true, _) => Secret::Clear,
            (false, true) => Secret::Keep,
            (false, false) => Secret::Set(password),
        };
        let user = (!user.is_empty()).then_some(user);
        Some((
            match self.kind {
                Kind::Http => Proxy::Http { host, port, user },
                _ => Proxy::Socks5 { host, port, user },
            },
            secret,
        ))
    }
}

impl Render for ProxyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        let mut kinds = vec![
            ("Direct", Kind::Direct),
            ("HTTP", Kind::Http),
            ("SOCKS5", Kind::Socks),
        ];
        // Without Orbot nothing would answer, but a choice made before stays visible.
        if kind == Kind::Orbot || cx.global::<Services>().platform.has_orbot() {
            kinds.push(("Orbot", Kind::Orbot));
        }
        col()
            .w_full()
            .gap(px(8.))
            .child(
                line()
                    .flex_wrap()
                    .gap_x(px(8.))
                    .children(kinds.into_iter().map(|(label, choice)| {
                        Chip::new(label, label)
                            .selected(choice == kind)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.kind = choice;
                                cx.notify();
                            }))
                    })),
            )
            .when(matches!(kind, Kind::Http | Kind::Socks), |this| {
                this.child(
                    line()
                        .items_start()
                        .gap(px(12.))
                        .child(div().flex_1().min_w_0().child(self.host.clone()))
                        .child(div().w(px(112.)).flex_none().child(self.port.clone())),
                )
                .child(self.user.clone())
                .child(self.password.clone())
            })
    }
}

pub struct ProxyPage {
    form: Entity<ProxyForm>,
    scroll: ScrollHandle,
    changed: bool,
    _watch: Vec<Subscription>,
}

impl ProxyPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let proxy = cx.global::<Services>().client.settings().proxy;
        let form = cx.new(|cx| ProxyForm::new(proxy, cx));
        let watch = vec![
            cx.observe(&form, |this: &mut Self, _, cx| {
                this.changed = true;
                cx.notify();
            }),
            cx.observe(&EventHub::entity(cx), |_, _, cx| cx.notify()),
        ];
        Self {
            form,
            scroll: ScrollHandle::new(),
            changed: false,
            _watch: watch,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((proxy, password)) = self.form.update(cx, |form, cx| form.read_form(cx)) else {
            crate::haptic(model::Haptic::Reject, cx);
            return;
        };
        let client = cx.global::<Services>().client.clone();
        let settings = Settings {
            proxy,
            ..client.settings()
        };
        let this = cx.weak_entity();
        action::run(
            "proxy",
            async move { client.save_settings(settings, password).await },
            move |answer, cx| match answer {
                Ok(()) => {
                    this.update(cx, |this, _| this.changed = false).ok();
                    shell::toast("Saved", cx);
                }
                Err(error) => shell::toast(error.to_string(), cx),
            },
            cx,
        );
    }
}

fn describe(proxy: Option<&Proxy>) -> String {
    match proxy {
        None => "Same as above".to_owned(),
        Some(Proxy::Direct) => "Direct".to_owned(),
        Some(Proxy::Http { host, port, .. }) => format!("HTTP {host}:{port}"),
        Some(Proxy::Socks5 { host, port, .. }) => format!("SOCKS5 {host}:{port}"),
        Some(Proxy::Orbot) => "Orbot".to_owned(),
    }
}

impl Page for ProxyPage {}

impl Render for ProxyPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let servers: Vec<_> = EventHub::entity(cx).read(cx).servers().cloned().collect();
        let page = col()
            .child(group_header("All servers", cx))
            .child(div().px(px(16.)).child(self.form.clone()))
            .when(!servers.is_empty(), |this| {
                this.child(group_header("Each server", cx))
            })
            .children(servers.into_iter().enumerate().map(|(place, server)| {
                let id = server.id.clone();
                Row::new(("server", place), server.name.clone())
                    .line(describe(server.proxy.as_ref()))
                    .trailing(div().p(px(12.)).child(Icon::ChevronRight.view(cx)))
                    .on_click(move |_, _, cx| {
                        shell::open(
                            Route::ServerEdit {
                                id: Some(id.clone()),
                                app: None,
                                url: String::new(),
                            },
                            cx,
                        );
                    })
            }));
        Scaffold::new("Proxy")
            .action(
                Button::text("save", "Save")
                    .busy(action::running("proxy", cx))
                    .disabled(!self.changed)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .body(form("proxy", &self.scroll, [page.into_any_element()]))
    }
}

#[cfg(test)]
mod tests {
    use super::fingerprint;

    #[test]
    fn a_fingerprint_in_any_writing() {
        let plain = "ab".repeat(32);
        let colons = ["AB"; 32].join(":");
        assert_eq!(fingerprint(&colons), Some(plain.clone()));
        assert_eq!(fingerprint(&plain), Some(plain));
        assert_eq!(fingerprint("ab"), None);
        assert_eq!(fingerprint(&"zz".repeat(32)), None);
    }
}
