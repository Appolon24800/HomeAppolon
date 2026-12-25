//! Adding, testing, editing and removing servers.

use std::sync::Arc;

use http::StatusCode;
use model::{
    AppType, Error, Event, Method, NotificationChannels, Probe, Proxy, Result, Secret, Server,
    ServerDraft, ServerId, Settings, ThemeSource, Trust,
};
use serde_json::Value;
use url::Url;

use crate::address::{ServerHint, join, linked_server, normalize, server_hint};
use crate::core::{Core, Target, blocking, looks_like_page};
use crate::net::Route;
use crate::secrets::Secrets;
use crate::state::{State, StoredProxy, StoredServer};

fn invalid<T>(text: &str) -> Result<T> {
    Err(Error::Invalid(text.to_owned()))
}

/// A secret after an edit, sealed.
fn sealed(secrets: &Secrets, edit: &Secret, old: Option<&String>) -> Result<Option<String>> {
    match edit {
        Secret::Keep => Ok(old.cloned()),
        Secret::Clear => Ok(None),
        Secret::Set(value) if value.trim().is_empty() => Ok(None),
        Secret::Set(value) => secrets.seal(value.trim()).map(Some),
    }
}

fn check_proxy(proxy: &Proxy) -> Result<()> {
    match proxy {
        Proxy::Direct | Proxy::Orbot => Ok(()),
        Proxy::Http { host, port, .. } | Proxy::Socks5 { host, port, .. } => {
            let host = host.trim();
            if host.is_empty() || host.contains(['/', ' ', '@']) {
                invalid("Enter the proxy's host name")
            } else if *port == 0 {
                invalid("Enter the proxy's port")
            } else {
                Ok(())
            }
        }
    }
}

/// What a draft becomes. The revision goes up when anything about the connection changed.
fn build(
    secrets: &Secrets,
    state: &State,
    draft: &ServerDraft,
    id: ServerId,
) -> Result<StoredServer> {
    let old = state.server(&id);
    let base_url = normalize(&draft.base_url, draft.app)?;
    if let Secret::Set(key) = &draft.api_key
        && !key.trim().bytes().all(|byte| byte.is_ascii_graphic())
    {
        return invalid("The API key holds a character that no key has");
    }
    let api_key = sealed(
        secrets,
        &draft.api_key,
        old.and_then(|old| old.api_key.as_ref()),
    )?;
    if api_key.is_none() {
        return invalid("Enter the API key");
    }
    if let Trust::Pinned(pin) = &draft.trust
        && crate::net::plain_fingerprint(pin).len() != 64
    {
        return invalid("A SHA-256 fingerprint has 64 digits");
    }
    let proxy = match &draft.proxy {
        Some(proxy) => {
            check_proxy(proxy)?;
            let old = old.and_then(|old| old.proxy.as_ref()?.password.as_ref());
            let password = sealed(secrets, &draft.proxy_password, old)?;
            Some(StoredProxy::new(proxy, password))
        }
        None => None,
    };
    let name = match draft.name.trim() {
        "" => draft.app.name(),
        name => name,
    };
    let basic_user = draft.basic_user.as_deref().map(str::trim);
    let basic_user = basic_user
        .filter(|user| !user.is_empty())
        .map(str::to_owned);
    let old_password = old.and_then(|old| old.basic_password.as_ref());
    let mut server = StoredServer {
        id,
        app: draft.app,
        name: name.to_owned(),
        base_url,
        api_key,
        basic_password: match &basic_user {
            Some(_) => sealed(secrets, &draft.basic_password, old_password)?,
            None => None,
        },
        basic_user,
        proxy,
        trust: (&draft.trust).into(),
        notifications: old.map(|old| old.notifications).unwrap_or_default(),
        revision: old.map_or(1, |old| old.revision),
    };
    if let Some(old) = old {
        let renamed = StoredServer {
            name: old.name.clone(),
            ..server.clone()
        };
        if renamed != *old {
            server.revision += 1;
        }
    }
    Ok(server)
}

impl Core {
    pub fn servers(&self) -> Vec<Server> {
        self.state
            .read(|state| state.servers.iter().map(StoredServer::shown).collect())
    }

    pub async fn save_server(self: Arc<Self>, draft: ServerDraft) -> Result<Server> {
        let id = match &draft.id {
            Some(id) => id.clone(),
            None => ServerId(self.new_id()?),
        };
        let core = self.clone();
        let (server, forget) = blocking(move || {
            let server = core.state.change(|state| {
                if draft.id.is_some() && state.server(&id).is_none() {
                    return invalid("This server was removed");
                }
                let server = build(&core.secrets, state, &draft, id)?;
                let twin = state.servers.iter().find(|known| {
                    known.id != server.id
                        && known.app == server.app
                        && known.base_url.eq_ignore_ascii_case(&server.base_url)
                });
                if let Some(twin) = twin {
                    let text = format!("{} already uses this address", twin.name);
                    return Err(Error::Invalid(text));
                }
                let mut forget = false;
                match state.servers.iter_mut().find(|known| known.id == server.id) {
                    Some(known) => {
                        forget = known.base_url != server.base_url || known.app != server.app;
                        *known = server.clone();
                    }
                    None => state.servers.push(server.clone()),
                }
                Ok((server.shown(), forget))
            })?;
            if server.1 {
                // The answers came from another server.
                core.cache.forget(&server.0.id).ok();
            }
            Ok(server)
        })
        .await?;
        self.drop_target(&server.id);
        self.rewatch();
        self.emit(Event::Servers);
        if forget {
            self.expire(&server.id, vec![String::new()]).await;
        }
        self.queue.hurry();
        self.kick.notify_one();
        Ok(server)
    }

    pub async fn delete_server(self: Arc<Self>, id: ServerId) -> Result<()> {
        let (core, gone) = (self.clone(), id.clone());
        blocking(move || {
            core.state.change(|state| {
                state.servers.retain(|server| server.id != gone);
                Ok(())
            })?;
            core.queue.forget(&gone);
            core.work.forget(&gone)?;
            core.cache.forget(&gone).ok();
            Ok(())
        })
        .await?;
        self.drop_target(&id);
        self.rewatch();
        self.emit(Event::Servers);
        self.emit(Event::Queue);
        self.publish_glance();
        Ok(())
    }

    pub async fn reorder_servers(self: Arc<Self>, ids: Vec<ServerId>) -> Result<()> {
        let core = self.clone();
        blocking(move || {
            core.state.change(|state| {
                // Servers that the list does not name keep their order behind the others.
                let place = |server: &StoredServer| {
                    let found = ids.iter().position(|id| *id == server.id);
                    found.unwrap_or(ids.len())
                };
                state.servers.sort_by_key(place);
                Ok(())
            })
        })
        .await?;
        self.emit(Event::Servers);
        Ok(())
    }

    pub async fn set_channels(
        self: Arc<Self>,
        id: ServerId,
        channels: NotificationChannels,
    ) -> Result<()> {
        let core = self.clone();
        blocking(move || {
            core.state.change(|state| {
                let server = state.servers.iter_mut().find(|server| server.id == id);
                let Some(server) = server else {
                    return invalid("This server was removed");
                };
                server.notifications = channels;
                Ok(())
            })
        })
        .await?;
        self.emit(Event::Servers);
        Ok(())
    }

    pub async fn save_settings(
        self: Arc<Self>,
        settings: Settings,
        password: Secret,
    ) -> Result<()> {
        check_proxy(&settings.proxy)?;
        let pocket = settings.pocket_id_url.as_deref().map(str::trim);
        let pocket = match pocket.filter(|url| !url.is_empty()) {
            Some(url) => {
                let full = match url.contains("://") {
                    true => url.to_owned(),
                    false => format!("https://{url}"),
                };
                let url = Url::parse(&full)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some());
                let Some(url) = url else {
                    return invalid("The Pocket ID address is not valid");
                };
                Some(url.as_str().trim_end_matches('/').to_owned())
            }
            None => None,
        };
        let core = self.clone();
        let moved = blocking(move || {
            core.state.change(|state| {
                let password = sealed(&core.secrets, &password, state.proxy.password.as_ref())?;
                let proxy = StoredProxy::new(&settings.proxy, password);
                let moved = proxy != state.proxy;
                if moved {
                    state.proxy = proxy;
                    state.revision += 1;
                }
                state.system_theme = settings.theme == ThemeSource::System;
                state.pocket_id_url = pocket;
                state.notifications = Some(settings.notifications);
                state.app_lock = settings.app_lock;
                Ok(moved)
            })
        })
        .await?;
        if moved {
            self.drop_targets();
            self.rewatch();
        }
        self.emit(Event::Settings);
        Ok(())
    }

    /// A connection as the draft describes it, with stored secrets where it keeps them.
    async fn draft_target(self: &Arc<Self>, draft: ServerDraft) -> Result<Target> {
        let core = self.clone();
        blocking(move || {
            let id = draft.id.clone().unwrap_or(ServerId(String::new()));
            let (server, global) = core.state.read(|state| {
                Ok::<_, Error>((
                    build(&core.secrets, state, &draft, id)?,
                    state.proxy.clone(),
                ))
            })?;
            let open = |value: &Option<String>| match value {
                Some(value) => core.secrets.open(value),
                None => Ok(String::new()),
            };
            let password = open(&server.basic_password)?;
            Ok(Target {
                base: Url::parse(&format!("{}/", server.base_url))
                    .map_err(|_| Error::Invalid("The address is not valid".into()))?,
                app: server.app,
                route: Route {
                    via: core.via(server.proxy.as_ref().unwrap_or(&global))?,
                    trust: (&server.trust).into(),
                },
                key: open(&server.api_key)?,
                login: server.basic_user.map(|user| (user, password)),
                revision: (0, 0),
                id: server.id,
            })
        })
        .await
    }

    pub async fn probe(self: Arc<Self>, draft: ServerDraft) -> Result<Probe> {
        self.forget_cookies();
        let app = draft.app;
        let target = self.draft_target(draft).await?;
        match self.read_status(&target, app).await? {
            Status::Is(probe) if probe.app == app => return Ok(probe),
            Status::Is(probe) => return Err(wrong_app(probe.app, app)),
            Status::Page => {
                return Err(Error::Invalid(format!(
                    "This address shows a web page and not {}. Check the address and its path.",
                    app.name()
                )));
            }
            Status::Nothing => {}
        }
        // An application of another kind answers under another path.
        for other in [AppType::Radarr, AppType::Lidarr, AppType::Bazarr] {
            let path = |app| api::Arr::new(&target.id, app).path("system/status");
            if path(other) == path(app) {
                continue;
            }
            if let Ok(Status::Is(probe)) = self.read_status(&target, other).await {
                return Err(wrong_app(probe.app, app));
            }
        }
        let text = format!("{} was not found at this address", app.name());
        Err(Error::Invalid(text))
    }

    async fn read_status(&self, target: &Target, app: AppType) -> Result<Status> {
        let path = api::Arr::new(&target.id, app).path("system/status");
        let url = join(&target.base_text(), &path, &[])?;
        let reply = self
            .call(target, Method::Get, url, None, self.options.wait / 2)
            .await
            .map_err(|failure| failure.error)?;
        if looks_like_page(&reply) {
            return Ok(Status::Page);
        }
        if reply.status == StatusCode::NOT_FOUND {
            return Ok(Status::Nothing);
        }
        if !reply.status.is_success() {
            return Err(crate::core::rejection(&reply, &target.key));
        }
        Ok(status_of(&reply.body).map_or(Status::Nothing, Status::Is))
    }

    /// Connects the server a link describes, or finds the one it already is. A link without a
    /// key works for a server whose web interface the user is signed in to.
    pub async fn connect_link(self: Arc<Self>, link: String) -> Result<ServerId> {
        if let Some(id) = linked_server(&link) {
            let known = self.state.read(|state| state.server(&id).is_some());
            return if known { Ok(id) } else { Err(Error::NotFound) };
        }
        let Some(ServerHint {
            app,
            base_url,
            api_key,
        }) = server_hint(&link)
        else {
            return invalid("This link names no server");
        };
        let known = self.state.read(|state| {
            let mut servers = state.servers.iter();
            servers
                .find(|server| server.app == app && server.base_url.eq_ignore_ascii_case(&base_url))
                .map(|server| server.id.clone())
        });
        // A link can come from anywhere, so it never changes a server that exists.
        if let Some(id) = known {
            return Ok(id);
        }
        let key = match api_key {
            Some(key) => key,
            None => self.key_from_web(app, &base_url).await?,
        };
        let draft = ServerDraft {
            id: None,
            app,
            name: app.name().to_owned(),
            base_url,
            api_key: Secret::Set(key),
            basic_user: None,
            basic_password: Secret::Keep,
            proxy: None,
            proxy_password: Secret::Keep,
            trust: model::Trust::default(),
        };
        self.clone().probe(draft.clone()).await?;
        Ok(self.save_server(draft).await?.id)
    }

    /// Reads the key that a web interface hands to a browser with a session.
    async fn key_from_web(self: &Arc<Self>, app: AppType, base_url: &str) -> Result<String> {
        self.forget_cookies();
        let invalid = |_| Error::Invalid("The address is not valid".into());
        let target = Target {
            id: ServerId(String::new()),
            app,
            base: Url::parse(&format!("{base_url}/")).map_err(invalid)?,
            route: self.global_route().await?,
            key: String::new(),
            login: None,
            revision: (0, 0),
        };
        let paths: &[&str] = match app {
            AppType::Bazarr => &[""],
            _ => &["initialize.json", "initialize.js"],
        };
        for path in paths {
            let url = join(base_url, path, &[])?;
            let wait = self.options.wait / 2;
            let reply = self.call(&target, Method::Get, url, None, wait).await;
            // Without a connection the web view cannot help either.
            let reply = match reply.map_err(|failure| failure.error) {
                Err(error) if error.is_transient() => return Err(error),
                Err(_) => break,
                Ok(reply) => reply,
            };
            if let Some(key) = find_key(&String::from_utf8_lossy(&reply.body)) {
                return Ok(key);
            }
        }
        // The page itself may get further, for example through a sign-in it renews by script.
        let key = self.platform.find_api_key(app, base_url).await;
        key.ok_or(Error::Unauthorized)
    }
}

/// The value after `apiKey` in JSON or in a script.
fn find_key(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower.get(from..)?.find("apikey") {
        from += at + "apikey".len();
        let rest = text
            .get(from..)?
            .trim_start_matches(['"', '\'', '\\'])
            .trim_start();
        let Some(rest) = rest.strip_prefix([':', '=']) else {
            continue;
        };
        let rest = rest.trim_start().trim_start_matches(['"', '\'', '\\']);
        let end = rest.find(|letter: char| !letter.is_ascii_alphanumeric());
        let key = rest.get(..end.unwrap_or(rest.len()))?;
        if key.len() >= 16 {
            return Some(key.to_owned());
        }
    }
    None
}

enum Status {
    Is(Probe),
    Page,
    Nothing,
}

fn wrong_app(found: AppType, wanted: AppType) -> Error {
    Error::Invalid(format!("This is {}, not {}", found.name(), wanted.name()))
}

fn status_of(body: &[u8]) -> Option<Probe> {
    let status: Value = serde_json::from_slice(body).ok()?;
    let text = |value: Option<&Value>| {
        let text = value?.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    if let Some(version) = text(status.pointer("/data/bazarr_version")) {
        return Some(Probe {
            app: AppType::Bazarr,
            version,
            instance_name: None,
        });
    }
    Some(Probe {
        app: AppType::from_slug(&text(status.get("appName"))?)?,
        version: text(status.get("version")).unwrap_or_default(),
        instance_name: text(status.get("instanceName")),
    })
}

#[cfg(test)]
mod tests {
    use super::find_key;

    #[test]
    fn keys_in_pages() {
        let key = "0123456789abcdef0123456789abcdef";
        for text in [
            format!("{{\"apiRoot\":\"/api\",\"apiKey\":\"{key}\"}}"),
            format!("window.Radarr = {{ apiKey: '{key}', x: 1 }}"),
            format!("window.Bazarr = {{\\\"apiKey\\\": \\\"{key}\\\"}}"),
            format!("var apiKeyName = 1; apikey=\"{key}\""),
        ] {
            assert_eq!(find_key(&text).as_deref(), Some(key), "{text}");
        }
        assert_eq!(find_key("{\"apiKey\":\"short\"}"), None);
        assert_eq!(find_key("<html>"), None);
        assert_eq!(find_key("apikey"), None);
    }
}
