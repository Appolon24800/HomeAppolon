//! Accounts of Pocket ID: the sheet that switches between them, and signing in.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, ObjectFit, RenderImage, Role, ScrollHandle, Subscription, Task, Window,
    div, img, px,
};
use model::{DeviceLogin, Error, Event, WebPage};

use super::home::{account_label, avatar};
use crate::hub::EventHub;
use crate::kit::{
    Button, FieldEvent, Icon, IconButton, Keyboard, Row, Scaffold, TextField, Type as _, col, form,
    line, linear_progress, spinner,
};
use crate::route::Route;
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, action, load};

const KEY: &str = "account";

fn show(answer: model::Result<()>, cx: &mut App) {
    match answer {
        Ok(()) => shell::close(cx),
        Err(error) => shell::toast(error.to_string(), cx),
    }
}

/// The sheet behind the avatar.
pub(crate) fn open_accounts(cx: &mut App) {
    shell::sheet(
        |window, cx| {
            let client = cx.global::<Services>().client.clone();
            let accounts = client.accounts();
            let busy = action::running(KEY, cx);
            let signed_in = accounts.iter().any(|account| account.active);
            let scheme = cx.scheme();
            let framed = |icon: Icon| {
                // As wide as the avatars above, so the texts line up.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(40.))
                    .child(icon.sized(px(24.), scheme.on_surface_variant))
            };
            col()
                .pb(px(8.))
                .child(
                    div()
                        .px(px(16.))
                        .pb(px(8.))
                        .title_medium()
                        .child("Accounts"),
                )
                .when(busy, |this| {
                    this.child(div().px(px(16.)).child(linear_progress(None, cx)))
                })
                .children(accounts.into_iter().map(|account| {
                    let label = account_label(&account);
                    let line = account.email.clone().unwrap_or(account.username.clone());
                    let (id, removed) = (account.id.clone(), account.id.clone());
                    let expired = account.expired;
                    let name = label.clone();
                    Row::new(("account", hash(&account.id)), label.clone())
                        .line(match expired {
                            true => format!("{line} · session expired"),
                            false => line,
                        })
                        .leading(avatar(Some(&account), 40., false, window, cx))
                        .disabled(busy)
                        .trailing(match account.active {
                            true => div()
                                .p(px(12.))
                                .child(Icon::Check.sized(px(24.), scheme.primary))
                                .into_any_element(),
                            false => {
                                IconButton::new("remove", Icon::Close, format!("Remove {label}"))
                                    .disabled(busy)
                                    .on_click(move |_, _, cx| {
                                        let removed = removed.clone();
                                        shell::confirm(
                                            "Remove account?",
                                            name.clone(),
                                            "Remove",
                                            move |_, cx| {
                                                let (client, id) = (
                                                    cx.global::<Services>().client.clone(),
                                                    removed.clone(),
                                                );
                                                action::run(
                                                    KEY,
                                                    async move { client.remove_account(&id).await },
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
                                    })
                                    .into_any_element()
                            }
                        })
                        .on_click(move |_, _, cx| {
                            if expired {
                                shell::close(cx);
                                return shell::open(Route::Login, cx);
                            }
                            let (client, id) = (cx.global::<Services>().client.clone(), id.clone());
                            action::run(
                                KEY,
                                async move { client.switch_account(Some(&id)).await },
                                show,
                                cx,
                            );
                        })
                }))
                .child(
                    Row::new("add", "Add account")
                        .leading(framed(Icon::Add))
                        .disabled(busy)
                        .on_click(|_, _, cx| {
                            shell::close(cx);
                            shell::open(Route::Login, cx);
                        }),
                )
                .when(signed_in, |this| {
                    this.child(
                        Row::new("sign-out", "Sign out")
                            .leading(framed(Icon::Logout))
                            .disabled(busy)
                            .on_click(|_, _, cx| {
                                let client = cx.global::<Services>().client.clone();
                                action::run(
                                    KEY,
                                    async move { client.switch_account(None).await },
                                    show,
                                    cx,
                                );
                            }),
                    )
                })
                .into_any_element()
        },
        cx,
    );
}

pub(crate) fn hash(text: &str) -> usize {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish() as usize
}

struct Device {
    login: DeviceLogin,
    picture: Option<Arc<RenderImage>>,
}

pub struct Login {
    code: Entity<TextField>,
    email: Entity<TextField>,
    mailed: Entity<TextField>,
    sent_to: Option<String>,
    device: Option<Device>,
    /// The sign-in that waits. Dropping it stops the questions to the server.
    waiting: Option<Task<()>>,
    asking: bool,
    /// The web page was opened, so a new account may come from there.
    on_web: bool,
    scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

impl Login {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let code = cx.new(|cx| TextField::new("Login code", cx).keyboard(Keyboard::Plain));
        let email = cx.new(|cx| TextField::new("Email", cx).keyboard(Keyboard::Plain));
        let mailed = cx.new(|cx| TextField::new("Emailed code", cx).keyboard(Keyboard::Plain));
        let watch = vec![
            cx.subscribe(&code, |this, _, event, cx| match event {
                FieldEvent::Submit => this.sign_in(cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&mailed, |this, _, event, cx| match event {
                FieldEvent::Submit => this.sign_in(cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&email, |this, _, event, cx| match event {
                FieldEvent::Submit => this.send_code(cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&EventHub::entity(cx), |this: &mut Self, _, event, cx| {
                let accounts = || cx.global::<Services>().client.accounts();
                if this.on_web
                    && matches!(event, Event::Account)
                    && accounts()
                        .iter()
                        .any(|account| account.active && !account.expired)
                {
                    this.on_web = false;
                    shell::pop(cx);
                }
            }),
        ];
        Self {
            code,
            email,
            mailed,
            sent_to: None,
            device: None,
            waiting: None,
            asking: false,
            on_web: false,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    /// Starts a sign-in that is approved in the browser or on another device.
    fn approve_elsewhere(&mut self, browser: bool, cx: &mut Context<Self>) {
        let services = cx.global::<Services>().clone();
        self.asking = true;
        self.on_web = false;
        self.waiting = Some(cx.spawn(async move |this, cx| {
            let done = async {
                let (login, approved) = services.client.login_with_device().await?;
                let url = login.url.clone();
                let picture = match browser {
                    true => None,
                    false => load::offload(&services.client, {
                        let url = url.clone();
                        move || qr_code(&url)
                    })
                    .await
                    .ok()
                    .flatten(),
                };
                this.update(cx, |this, cx| {
                    this.device = Some(Device { login, picture });
                    cx.notify();
                })
                .ok();
                if browser {
                    services.platform.open_external(&url);
                }
                approved.await
            }
            .await;
            this.update(cx, |this, cx| {
                this.asking = false;
                this.device = None;
                cx.notify();
                match done {
                    Ok(_) => shell::pop(cx),
                    Err(error) => shell::toast(error.to_string(), cx),
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Asks the passkey app of this device, and takes the browser when none can answer.
    pub(crate) fn use_passkey(&mut self, cx: &mut Context<Self>) {
        let client = cx.global::<Services>().client.clone();
        self.asking = true;
        self.on_web = false;
        self.waiting = Some(cx.spawn(async move |this, cx| {
            let done = client.login_with_passkey().await;
            this.update(cx, |this, cx| {
                this.asking = false;
                cx.notify();
                match done {
                    Ok(Some(_)) => shell::pop(cx),
                    Ok(None) => this.approve_elsewhere(true, cx),
                    Err(Error::Cancelled) => {}
                    Err(error) => shell::toast(error.to_string(), cx),
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        self.device = None;
        self.asking = false;
        cx.notify();
    }

    fn send_code(&mut self, cx: &mut Context<Self>) {
        let email = self.email.read(cx).trimmed().to_owned();
        if email.is_empty() || self.asking {
            return;
        }
        if !email.contains('@') {
            self.email.update(cx, |field, cx| {
                field.set_error(Some("Not an email address"), cx);
            });
            return;
        }
        let client = cx.global::<Services>().client.clone();
        let this = cx.weak_entity();
        action::run(
            "login",
            {
                let email = email.clone();
                async move { client.send_login_code(&email).await }
            },
            move |answer, cx| {
                this.update(cx, |this, cx| {
                    match answer {
                        Ok(()) => {
                            this.sent_to = Some(email.clone());
                            this.mailed.update(cx, |field, cx| {
                                field.set_support(format!("Sent to {email}"), cx);
                            });
                        }
                        Err(error) => this.email.update(cx, |field, cx| {
                            field.set_error(Some(error.to_string()), cx);
                        }),
                    }
                    cx.notify();
                })
                .ok();
            },
            cx,
        );
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let field = match self.mailed.read(cx).is_empty() {
            true => self.code.clone(),
            false => self.mailed.clone(),
        };
        let code = field.read(cx).trimmed().to_owned();
        if code.is_empty() || self.asking {
            return;
        }
        self.on_web = false;
        let client = cx.global::<Services>().client.clone();
        let this = cx.weak_entity();
        action::run(
            "login",
            async move { client.login_with_code(&code).await },
            move |answer, cx| {
                // Without its page, the answer has nobody to tell.
                if this.upgrade().is_none() {
                    return;
                }
                match answer {
                    Ok(_) => shell::pop(cx),
                    Err(error) => field.update(cx, |field, cx| {
                        field.set_error(Some(error.to_string()), cx);
                    }),
                }
            },
            cx,
        );
    }

    /// The shell adopts the session of the web page, and `Event::Account` tells of it.
    pub(crate) fn open_web_login(&mut self, cx: &mut Context<Self>) {
        let services = cx.global::<Services>().clone();
        let url = pocket_id(cx);
        services.platform.open_web(WebPage {
            url,
            title: "Sign in".to_owned(),
            login: true,
        });
        self.on_web = true;
    }
}

pub(crate) fn pocket_id(cx: &App) -> String {
    cx.global::<Services>()
        .client
        .settings()
        .pocket_id_url
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| "https://auth.appolon.dev".to_owned())
}

/// A QR code, one pixel for each of its squares, with the quiet edge scanners need.
fn qr_code(text: &str) -> Option<Arc<RenderImage>> {
    const EDGE: usize = 4;
    const SCALE: usize = 12;
    let code = qrcode::QrCode::new(text).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let side = (width + 2 * EDGE) * SCALE;
    let picture = image::RgbaImage::from_fn(side as u32, side as u32, |x, y| {
        let at = |place: u32| {
            (place as usize / SCALE)
                .checked_sub(EDGE)
                .filter(|at| *at < width)
        };
        let dark = match (at(x), at(y)) {
            (Some(x), Some(y)) => colors.get(y * width + x) == Some(&qrcode::Color::Dark),
            _ => false,
        };
        image::Rgba(if dark {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 255]
        })
    });
    Some(Arc::new(RenderImage::new([image::Frame::new(picture)])))
}

impl Page for Login {}

impl Render for Login {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let running = action::running("login", cx);
        let busy = running || self.asking;
        let has_code = !self.code.read(cx).is_empty() || !self.mailed.read(cx).is_empty();
        let has_email = !self.email.read(cx).is_empty();
        let device = self.device.as_ref().map(|device| {
            let code = &device.login.code;
            let code = match (code.len() > 4).then(|| code.split_at_checked(4)).flatten() {
                Some((start, end)) if !code.contains('-') => format!("{start}-{end}"),
                _ => code.clone(),
            };
            col()
                .items_center()
                .gap(px(12.))
                .p(px(20.))
                .rounded(px(16.))
                .bg(scheme.container_high)
                .when_some(device.picture.clone(), |this, picture| {
                    this.child(
                        div()
                            .id("qr")
                            .role(Role::Image)
                            .aria_label("Sign-in QR code")
                            .rounded(px(12.))
                            .overflow_hidden()
                            .bg(gpui::white())
                            .size(px(220.))
                            .child(img(picture).size_full().object_fit(ObjectFit::Contain)),
                    )
                })
                .child(
                    div()
                        .headline_medium()
                        .text_color(scheme.on_surface)
                        .child(code),
                )
                .child(
                    line()
                        .gap(px(8.))
                        .child(spinner(px(16.), scheme.primary))
                        .child(
                            div()
                                .body_medium()
                                .text_color(scheme.on_surface_variant)
                                .child("Waiting for approval"),
                        ),
                )
                .child(
                    line()
                        .child({
                            let url = device.login.url.clone();
                            Button::text("copy", "Copy link").on_click(move |_, _, cx| {
                                cx.global::<Services>().platform.copy(&url, false);
                                shell::toast("Copied", cx);
                            })
                        })
                        .child(
                            Button::text("cancel", "Cancel")
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        ),
                )
                .into_any_element()
        });
        let host = pocket_id(cx);
        let host = host
            .trim_start_matches("https://")
            .trim_end_matches('/')
            .to_owned();
        let parts = [
            Some(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(12.))
                    .child(
                        div()
                            .p(px(20.))
                            .rounded(px(28.))
                            .bg(scheme.primary_container)
                            .child(Icon::Lock.sized(px(32.), scheme.on_primary_container)),
                    )
                    .child(
                        div()
                            .headline_small()
                            .text_color(scheme.on_surface)
                            .child("Pocket ID"),
                    )
                    .into_any_element(),
            ),
            device,
            Some(
                Button::filled("passkey", "Sign in with a passkey")
                    .icon(Icon::Fingerprint)
                    .wide()
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.use_passkey(cx)))
                    .into_any_element(),
            ),
            Some(
                Button::outlined("device", "Sign in with another device")
                    .wide()
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.approve_elsewhere(false, cx)))
                    .into_any_element(),
            ),
            Some(self.code.clone().into_any_element()),
            Some(self.email.clone().into_any_element()),
            Some(
                Button::tonal(
                    "send",
                    match self.sent_to {
                        Some(_) => "Send a new code",
                        None => "Send the code",
                    },
                )
                .wide()
                .disabled(busy || !has_email)
                .on_click(cx.listener(|this, _, _, cx| this.send_code(cx)))
                .into_any_element(),
            ),
            self.sent_to
                .is_some()
                .then(|| self.mailed.clone().into_any_element()),
            Some(
                Button::filled("sign-in", "Sign in")
                    .wide()
                    .busy(running && has_code)
                    .disabled(busy || !has_code)
                    .on_click(cx.listener(|this, _, _, cx| this.sign_in(cx)))
                    .into_any_element(),
            ),
            Some(
                line()
                    .justify_center()
                    .child(
                        Button::text("web", host)
                            .icon(Icon::OpenInNew)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.open_web_login(cx))),
                    )
                    .into_any_element(),
            ),
        ];
        Scaffold::new("Sign in").body(form(
            "login",
            &self.scroll,
            [col()
                .px(px(24.))
                .gap(px(12.))
                .children(parts.into_iter().flatten())
                .into_any_element()],
        ))
    }
}
