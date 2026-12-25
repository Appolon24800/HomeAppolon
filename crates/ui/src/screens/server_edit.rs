//! Adding and editing a server.

use gpui::prelude::*;
use gpui::{App, Context, Entity, Global, ScrollHandle, Subscription, Task, Window, div, px};
use model::{AppType, Error, Probe, Proxy, Secret, Server, ServerDraft, ServerId, Trust};

use super::proxy::{ProxyForm, fingerprint};
use crate::hub;
use crate::kit::{
    Button, Chip, FieldEvent, Icon, IconButton, Keyboard, Row, Scaffold, Switch, TextField,
    Type as _, col, form, group_header, line,
};
use crate::route::Route;
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, action, link};

/// A key on its way to the form. It never enters a route, because routes are written to disk.
struct Carried(String);
impl Global for Carried {}

pub(crate) fn open_with_key(app: AppType, url: String, key: String, cx: &mut App) {
    cx.set_global(Carried(key));
    shell::open(
        Route::ServerEdit {
            id: None,
            app: Some(app),
            url,
        },
        cx,
    );
}

enum Test {
    Idle,
    Running(#[allow(dead_code)] Task<()>),
    Done(Result<Probe, Error>),
}

pub struct ServerEdit {
    original: Option<Server>,
    app: AppType,
    /// Whether the user chose the app, so an address no longer does.
    app_chosen: bool,
    name: Entity<TextField>,
    url: Entity<TextField>,
    key: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    pin: Entity<TextField>,
    trust: Trust,
    own_proxy: bool,
    proxy: Entity<ProxyForm>,
    advanced: bool,
    changed: bool,
    test: Test,
    save_error: Option<Error>,
    scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

/// The address with a scheme and without a slash at its end. `None` when it is none.
pub(crate) fn normalized(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.contains("://") {
        true => text.to_owned(),
        false => format!("http://{text}"),
    };
    let mut url = url::Url::parse(&text).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str()?.is_empty() {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url.as_str().trim_end_matches('/').to_owned())
}

impl ServerEdit {
    pub fn new(
        id: Option<ServerId>,
        app: Option<AppType>,
        url: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let original = id.as_ref().and_then(|id| hub::server(id, cx));
        let carried = match cx.has_global::<Carried>() {
            true => cx.remove_global::<Carried>().0,
            false => String::new(),
        };
        let server = original.as_ref();
        let app_type = server
            .map(|server| server.app)
            .or(app)
            .or_else(|| link::app_of(&url))
            .unwrap_or(AppType::Radarr);
        let field = |label: &'static str, value: String, cx: &mut Context<Self>| {
            cx.new(|cx| TextField::new(label, cx).value(value))
        };
        let name = field(
            "Name",
            server.map_or_else(
                || app.map(|app| app.name().to_owned()).unwrap_or_default(),
                |server| server.name.clone(),
            ),
            cx,
        );
        let address = server.map_or(url, |server| server.base_url.clone());
        let new = server.is_none();
        let url = cx.new(|cx| {
            let field = TextField::new("Address", cx)
                .value(address.trim_end_matches('/').to_owned())
                .keyboard(Keyboard::Plain);
            if new && address.is_empty() {
                field.autofocus()
            } else {
                field
            }
        });
        let key = cx.new(|cx| {
            let field = TextField::new("API key", cx).secret().value(carried);
            if new {
                field
            } else {
                field.placeholder("Unchanged")
            }
        });
        let user = cx.new(|cx| {
            TextField::new("User name", cx)
                .value(
                    server
                        .and_then(|server| server.basic_user.clone())
                        .unwrap_or_default(),
                )
                .keyboard(Keyboard::Plain)
        });
        let stored_password = server.is_some_and(|server| server.has_basic_password);
        let password = cx.new(|cx| {
            let field = TextField::new("Password", cx).secret();
            if stored_password {
                field.placeholder("Unchanged")
            } else {
                field
            }
        });
        let trust = server
            .map(|server| server.trust.clone())
            .unwrap_or_default();
        let pin = cx.new(|cx| {
            TextField::new("Certificate SHA-256", cx)
                .value(match &trust {
                    Trust::Pinned(pin) => pin.clone(),
                    _ => String::new(),
                })
                .keyboard(Keyboard::Plain)
        });
        let own_proxy = server.is_some_and(|server| server.proxy.is_some());
        let proxy = cx.new(|cx| {
            ProxyForm::new(
                server
                    .and_then(|server| server.proxy.clone())
                    .unwrap_or_default(),
                cx,
            )
        });
        let advanced = own_proxy
            || trust != Trust::System
            || server.is_some_and(|server| server.basic_user.is_some());
        let mut watch: Vec<_> = [&name, &key, &user, &password, &pin]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this: &mut Self, _, event, cx| match event {
                    FieldEvent::Changed => this.touched(cx),
                    FieldEvent::Submit => this.run_test(cx),
                })
            })
            .collect();
        watch.push(cx.subscribe(&url, |this: &mut Self, field, event, cx| {
            if *event == FieldEvent::Submit {
                return this.run_test(cx);
            }
            if !this.app_chosen
                && this.original.is_none()
                && let Some(text) = normalized(field.read(cx).text())
                && let Some(app) = link::app_of(&text)
            {
                this.set_app(app, cx);
            }
            this.touched(cx);
        }));
        watch.push(cx.observe(&proxy, |this: &mut Self, _, cx| this.touched(cx)));
        Self {
            original,
            app: app_type,
            app_chosen: app.is_some(),
            name,
            url,
            key,
            user,
            password,
            pin,
            trust,
            own_proxy,
            proxy,
            advanced,
            changed: false,
            test: Test::Idle,
            save_error: None,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    /// Anything changed: the result of a test is about something else now.
    fn touched(&mut self, cx: &mut Context<Self>) {
        self.changed = true;
        self.test = Test::Idle;
        self.save_error = None;
        cx.notify();
    }

    fn set_app(&mut self, app: AppType, cx: &mut Context<Self>) {
        // The name follows the app until the user writes one.
        let named = self.name.read(cx).trimmed().to_owned();
        if named.is_empty() || named == self.app.name() {
            self.name
                .update(cx, |field, cx| field.set_text(app.name(), cx));
        }
        self.app = app;
    }

    /// The form as the engine takes it, or marks what is missing.
    fn draft(&mut self, cx: &mut Context<Self>) -> Option<ServerDraft> {
        let mut fine = true;
        let mut check =
            |field: &Entity<TextField>, wrong: bool, says: &'static str, cx: &mut Context<Self>| {
                if wrong {
                    fine = false;
                    field.update(cx, |field, cx| field.set_error(Some(says), cx));
                }
            };
        let new = self.original.is_none();
        let url = normalized(self.url.read(cx).text());
        let empty = |field: &Entity<TextField>, cx: &Context<Self>| field.read(cx).is_empty();
        let (no_key, no_user, no_password) = (
            empty(&self.key, cx),
            empty(&self.user, cx),
            empty(&self.password, cx),
        );
        let stored_password = self
            .original
            .as_ref()
            .is_some_and(|server| server.has_basic_password);
        check(&self.url, url.is_none(), "Not an address", cx);
        check(&self.key, new && no_key, "Needed", cx);
        check(
            &self.user,
            no_user && !no_password,
            "Needed with a password",
            cx,
        );
        check(
            &self.password,
            !no_user && no_password && !stored_password,
            "Needed with a user name",
            cx,
        );
        let pin = self.pin.read(cx).trimmed().to_owned();
        let trust = match &self.trust {
            Trust::Pinned(_) => match fingerprint(&pin) {
                Some(pin) => Trust::Pinned(pin),
                None => {
                    check(&self.pin, true, "64 letters and digits", cx);
                    Trust::System
                }
            },
            trust => trust.clone(),
        };
        let proxy = match self.own_proxy {
            true => self.proxy.update(cx, |proxy, cx| proxy.read_form(cx)),
            false => Some((Proxy::Direct, Secret::Clear)),
        };
        if !fine || proxy.is_none() {
            self.advanced |= proxy.is_none() || !no_password || !no_user;
            crate::haptic(model::Haptic::Reject, cx);
            cx.notify();
            return None;
        }
        let (proxy, proxy_password) = proxy?;
        let secret = |field: &Entity<TextField>, cx: &Context<Self>| match field.read(cx).trimmed()
        {
            "" => Secret::Keep,
            text => Secret::Set(text.to_owned()),
        };
        let name = self.name.read(cx).trimmed().to_owned();
        Some(ServerDraft {
            id: self.original.as_ref().map(|server| server.id.clone()),
            app: self.app,
            name: if name.is_empty() {
                self.app.name().to_owned()
            } else {
                name
            },
            base_url: url?,
            api_key: secret(&self.key, cx),
            basic_user: (!no_user).then(|| self.user.read(cx).trimmed().to_owned()),
            basic_password: match no_user {
                true => Secret::Clear,
                false => match self.password.read(cx).text() {
                    "" => Secret::Keep,
                    text => Secret::Set(text.to_owned()),
                },
            },
            proxy: self.own_proxy.then_some(proxy),
            proxy_password,
            trust,
        })
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        if matches!(self.test, Test::Running(_)) {
            return;
        }
        let Some(draft) = self.draft(cx) else { return };
        let client = cx.global::<Services>().client.clone();
        self.test = Test::Running(cx.spawn(async move |this, cx| {
            let answer = client.probe(draft).await;
            this.update(cx, |this, cx| {
                this.test = Test::Done(answer);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft(cx) else { return };
        let client = cx.global::<Services>().client.clone();
        let this = cx.weak_entity();
        let new = self.original.is_none();
        action::run(
            "save server",
            async move { client.save_server(draft).await },
            move |answer, cx| match answer {
                Ok(server) => {
                    if this.upgrade().is_some() {
                        shell::pop(cx);
                        if new {
                            shell::open_server(server.id, cx);
                        }
                    }
                }
                Err(error) => {
                    let shown = this.update(cx, |this, cx| {
                        this.save_error = Some(error.clone());
                        cx.notify();
                    });
                    if shown.is_err() {
                        shell::toast(error.to_string(), cx);
                    }
                }
            },
            cx,
        );
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        let platform = cx.global::<Services>().platform.clone();
        let this = cx.weak_entity();
        action::run(
            "scan",
            async move { Ok(platform.scan_qr().await) },
            move |answer, cx| {
                let Ok(Some(text)) = answer else { return };
                this.update(cx, |this, cx| match link::parse(&text) {
                    // A code may hold the whole server, not the key alone.
                    Some(link::Link::Connect { app, url, key }) => {
                        this.app_chosen = true;
                        this.set_app(app, cx);
                        this.url.update(cx, |field, cx| field.set_text(url, cx));
                        this.key.update(cx, |field, cx| field.set_text(key, cx));
                    }
                    _ => this
                        .key
                        .update(cx, |field, cx| field.set_text(text.trim().to_owned(), cx)),
                })
                .ok();
            },
            cx,
        );
    }

    fn pin_certificate(&mut self, pin: String, cx: &mut Context<Self>) {
        self.trust = Trust::Pinned(pin.clone());
        self.advanced = true;
        self.pin.update(cx, |field, cx| field.set_text(pin, cx));
        self.touched(cx);
        self.run_test(cx);
    }
}

/// A fingerprint in groups a person can compare.
fn spaced(pin: &str) -> String {
    pin.as_bytes()
        .chunks(4)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

impl Page for ServerEdit {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.changed {
            return false;
        }
        let this = cx.weak_entity();
        shell::confirm(
            "Discard changes?",
            "",
            "Discard",
            move |_, cx| {
                this.update(cx, |this, _| this.changed = false).ok();
                shell::pop(cx);
            },
            cx,
        );
        true
    }

    fn holds_back(&self, _: &App) -> bool {
        self.changed
    }
}

impl Render for ServerEdit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let saving = action::running("save server", cx);
        let testing = matches!(self.test, Test::Running(_));
        let result = match (&self.save_error, &self.test) {
            (Some(error), _) | (None, Test::Done(Err(error))) => Some(Err(error.clone())),
            (None, Test::Done(Ok(probe))) => Some(Ok(probe.clone())),
            _ => None,
        };
        let result = result.map(|result| {
            let (icon, color, text) = match &result {
                Ok(probe) => (
                    Icon::CheckCircle,
                    crate::theme::healthy(),
                    match probe.app == self.app {
                        true => format!("Connected to {} {}", probe.app.name(), probe.version),
                        false => format!("This is {}, not {}", probe.app.name(), self.app.name()),
                    },
                ),
                Err(error) => (Icon::ErrorOutline, scheme.error, error.to_string()),
            };
            let pin = match &result {
                Err(Error::Certificate { fingerprint }) => fingerprint.clone(),
                _ => None,
            };
            col()
                .gap(px(4.))
                .child(
                    line()
                        .id("result")
                        .role(gpui::Role::Status)
                        .aria_label(text.clone())
                        .gap(px(12.))
                        .child(icon.sized(px(24.), color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .body_medium()
                                .text_color(scheme.on_surface)
                                .child(text),
                        ),
                )
                .when_some(pin, |this, pin| {
                    this.child(
                        div()
                            .pl(px(36.))
                            .body_small()
                            .text_color(scheme.on_surface_variant)
                            .child(spaced(&pin)),
                    )
                    .child(line().pl(px(24.)).child(
                        Button::text("pin", "Trust this certificate").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.pin_certificate(pin.clone(), cx)
                            }),
                        ),
                    ))
                })
        });
        let editing = self.original.is_some();
        let app = self.app;
        let chips = line()
            .flex_wrap()
            .gap_x(px(8.))
            .children(AppType::ALL.into_iter().map(|choice| {
                Chip::new(choice.slug(), choice.name())
                    .selected(choice == app)
                    // Another app at the same address is another server.
                    .disabled(editing && choice != app)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.app_chosen = true;
                        this.set_app(choice, cx);
                        this.touched(cx);
                    }))
            }));
        let trust = self.trust.clone();
        let choices = [
            ("Check certificates", Trust::System),
            ("Trust one certificate", Trust::Pinned(String::new())),
            ("Trust any certificate", Trust::AcceptAny),
        ];
        let advanced =
            self.advanced.then(|| {
                col()
                    .gap(px(8.))
                    .child(
                        div()
                            .mx(px(-16.))
                            .child(group_header("Login of a reverse proxy", cx)),
                    )
                    .child(self.user.clone())
                    .child(self.password.clone())
                    .child(div().mx(px(-16.)).child(group_header("Certificate", cx)))
                    .child(col().mx(px(-16.)).children(choices.into_iter().map(
                        |(label, choice)| {
                            let on =
                                std::mem::discriminant(&choice) == std::mem::discriminant(&trust);
                            Row::new(label, label)
                                .leading(crate::kit::Radio(on))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.trust = choice.clone();
                                    this.touched(cx);
                                }))
                        },
                    )))
                    .when(matches!(trust, Trust::Pinned(_)), |this| {
                        this.child(self.pin.clone())
                    })
                    .child(div().mx(px(-16.)).child(group_header("Proxy", cx)))
                    .child(
                        div().mx(px(-16.)).child(
                            Row::new("own-proxy", "Use its own proxy")
                                .trailing(
                                    Switch::new("own", self.own_proxy, "Use its own proxy")
                                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                                            this.own_proxy = *on;
                                            this.touched(cx);
                                        })),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.own_proxy = !this.own_proxy;
                                    this.touched(cx);
                                })),
                        ),
                    )
                    .when(self.own_proxy, |this| this.child(self.proxy.clone()))
            });
        let page = col()
            .px(px(16.))
            .gap(px(8.))
            .child(chips)
            .child(self.url.clone())
            .child(
                line()
                    .items_start()
                    .gap(px(4.))
                    .child(div().flex_1().min_w_0().child(self.key.clone()))
                    .child(
                        div().pt(px(12.)).child(
                            IconButton::new("scan", Icon::QrCodeScanner, "Scan a QR code")
                                .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                        ),
                    ),
            )
            .child(self.name.clone())
            .child(
                line()
                    .pt(px(4.))
                    .justify_between()
                    .child(
                        Button::outlined("test", "Test")
                            .busy(testing)
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, _, cx| this.run_test(cx))),
                    )
                    .child(
                        Button::text(
                            "advanced",
                            if self.advanced {
                                "Fewer options"
                            } else {
                                "More options"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.advanced = !this.advanced;
                            cx.notify();
                        })),
                    ),
            )
            .children(result)
            .children(advanced);
        let delete = self.original.clone().map(|server| {
            IconButton::new("delete", Icon::Delete, "Delete")
                .on_click(cx.listener(move |this, _, _, cx| {
                    // Its page leaves by itself once the server is gone.
                    this.changed = false;
                    super::servers::delete(&server, |_| {}, cx);
                }))
                .into_any_element()
        });
        Scaffold::new(if editing { "Edit server" } else { "Add server" })
            .closes()
            .actions(delete)
            .action(
                Button::text("save", "Save")
                    .busy(saving)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .body(form("server-edit", &self.scroll, [page.into_any_element()]))
    }
}

#[cfg(test)]
mod tests {
    use super::normalized;

    #[test]
    fn addresses() {
        assert_eq!(
            normalized("nas:7878/radarr/"),
            Some("http://nas:7878/radarr".into())
        );
        assert_eq!(normalized(" https://a.b/ "), Some("https://a.b".into()));
        assert_eq!(normalized("http://"), None);
        assert_eq!(normalized("ftp://a.b"), None);
        assert_eq!(normalized(""), None);
        assert_eq!(
            normalized("[fd00::1]:7878"),
            Some("http://[fd00::1]:7878".into())
        );
    }
}
