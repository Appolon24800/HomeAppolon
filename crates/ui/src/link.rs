//! Links into the app: notifications, the widget, a QR code, another app's share, and the
//! services of the dashboard.

use gpui::App;
use gpui::prelude::*;
use model::{AppType, Secret, ServerDraft, ServerId, Trust, WebPage};
use url::Url;

use crate::hub::EventHub;
use crate::kit::Button;
use crate::route::Route;
use crate::{Services, action, shell};

#[derive(Debug, PartialEq)]
pub(crate) enum Link {
    Home,
    Server(ServerId),
    /// A server with its key, ready to add.
    Connect {
        app: AppType,
        url: String,
        key: String,
    },
    Queue,
    Calendar,
    Settings,
    Share(String),
    /// Any other page: a service of the dashboard or a site.
    Page(String),
}

const KEYS: [&str; 3] = ["apikey", "api_key", "x-api-key"];

/// The app a URL names in its host or path, such as `radarr.example.org` or `/radarr`.
pub(crate) fn app_of(url: &str) -> Option<AppType> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str().unwrap_or_default().to_owned();
    host.split('.')
        .chain(url.path().split('/'))
        .find_map(AppType::from_slug)
}

pub(crate) fn parse(text: &str) -> Option<Link> {
    let text = text.trim();
    let url = Url::parse(text).ok()?;
    let mut fields: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| (name.to_lowercase(), value.into_owned()))
        .collect();
    // Some dashboards put the key behind the `#`.
    if let Some(fragment) = url.fragment() {
        fields.extend(
            url::form_urlencoded::parse(fragment.as_bytes())
                .map(|(name, value)| (name.to_lowercase(), value.into_owned())),
        );
    }
    let field = |names: &[&str]| {
        fields
            .iter()
            .find(|(name, value)| names.contains(&name.as_str()) && !value.trim().is_empty())
            .map(|(_, value)| value.trim().to_owned())
    };
    let ours = url.scheme() == "homelab" && url.host_str() == Some("arr");
    if !ours && !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mut path = url.path_segments().into_iter().flatten().map(|part| {
        percent_encoding::percent_decode_str(part)
            .decode_utf8_lossy()
            .into_owned()
    });
    if ours {
        match (path.next().as_deref(), path.next(), path.next()) {
            (Some("server"), Some(id), None) if !id.trim().is_empty() => {
                return Some(Link::Server(ServerId(id)));
            }
            (Some("queue"), None, _) => return Some(Link::Queue),
            (Some("calendar"), None, _) => return Some(Link::Calendar),
            (Some("settings"), None, _) => return Some(Link::Settings),
            (Some("share"), None, _) => {
                return Some(field(&["text"]).map_or(Link::Home, Link::Share));
            }
            _ => {}
        }
    }
    if let Some(key) = field(&KEYS) {
        let target = field(&["url", "server", "base"]);
        if let Some(base) = target.or_else(|| (!ours).then(|| text.to_owned())) {
            let app = field(&["app", "type"])
                .and_then(|name| AppType::from_slug(&name))
                .or_else(|| app_of(&base));
            if let (Some(app), Some(url)) = (app, base_of(&base)) {
                return Some(Link::Connect { app, url, key });
            }
        }
    }
    match ours {
        true => Some(Link::Home),
        false => Some(Link::Page(text.to_owned())),
    }
}

/// The address of a server without the key and without the path of an API call.
fn base_of(text: &str) -> Option<String> {
    let mut url = Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let parts: Vec<&str> = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    const TAIL: [&str; 9] = [
        "api", "ping", "login", "content", "feed", "signalr", "health", "system", "status",
    ];
    let end = parts
        .iter()
        .position(|part| TAIL.contains(&part.to_lowercase().as_str()))
        .unwrap_or(parts.len());
    let path = parts[..end].join("/");
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Some(url.as_str().trim_end_matches('/').to_owned())
}

/// Opens a link, one of the app's own or the address of a service.
pub fn open_link(link: &str, cx: &mut App) {
    match parse(link) {
        None | Some(Link::Home) => shell::go_home(cx),
        Some(Link::Server(id)) => match EventHub::entity(cx).read(cx).server(&id).is_some() {
            true => shell::open_server(id, cx),
            false => shell::open(Route::Servers, cx),
        },
        Some(Link::Connect { app, url, key }) => connect(app, url, key, cx),
        Some(Link::Queue) => open_first(crate::arr::Page::Queue, cx),
        Some(Link::Calendar) => open_first(crate::arr::Page::Calendar, cx),
        Some(Link::Settings) => shell::open(Route::Settings, cx),
        Some(Link::Share(text)) => {
            let query = crate::screens::search::shared_query(&text);
            shell::open(Route::Search { query }, cx);
        }
        Some(Link::Page(url)) => {
            let services = cx.global::<Services>();
            let board = services.client.dashboard();
            let trimmed = url.trim_end_matches('/');
            // The dashboard's own address opens the app and nothing else.
            if Url::parse(&url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .as_deref()
                == Some("home.appolon.dev")
                && Url::parse(&url).is_ok_and(|url| url.path() == "/")
            {
                return shell::go_home(cx);
            }
            let name = board
                .iter()
                .flat_map(|board| &board.groups)
                .flat_map(|group| &group.services)
                .find(|service| service.url.trim_end_matches('/') == trimmed)
                .map(|service| service.name.clone())
                .unwrap_or_default();
            open_service(url, name, cx);
        }
    }
}

/// The queue or calendar of the first server that has one.
fn open_first(page: crate::arr::Page, cx: &mut App) {
    let server = EventHub::entity(cx)
        .read(cx)
        .servers()
        .find(|server| crate::arr::covers(server.app))
        .map(|server| server.id.clone());
    match server {
        Some(server) => shell::open(Route::Arr { server, page }, cx),
        None => shell::open(Route::Servers, cx),
    }
}

/// A tap on a service: its native screens when a server is stored for it, setup when it is an app
/// this one knows, and otherwise its web page.
pub(crate) fn open_service(url: String, name: String, cx: &mut App) {
    let client = cx.global::<Services>().client.clone();
    if let Some(id) = client.server_for_url(&url) {
        return shell::open_server(id, cx);
    }
    match app_of(&url) {
        Some(app) => crate::screens::connect::open(app, url, name, cx),
        None => open_web(url, name, cx),
    }
}

pub(crate) fn open_web(url: String, title: String, cx: &App) {
    cx.global::<Services>().platform.open_web(WebPage {
        url,
        title,
        login: false,
    });
}

/// Offers to add a server from a link. Any web page can hold such a link, so it shows where the
/// app would connect to and asks. A server that is already there stays as it is.
pub(crate) fn connect(app: AppType, url: String, key: String, cx: &mut App) {
    let client = cx.global::<Services>().client.clone();
    if let Some(id) = client.server_for_url(&url) {
        return shell::open_server(id, cx);
    }
    let text = gpui::SharedString::from(url.clone());
    shell::dialog(
        move |_, cx| {
            let (url, key) = (url.clone(), key.clone());
            shell::dialog_frame(
                format!("Add {}?", app.name()),
                gpui::div().child(crate::kit::said("text", text.clone())),
                [
                    Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                    Button::text("add", "Add").on_click(move |_, _, cx| {
                        shell::close(cx);
                        add(app, url.clone(), key.clone(), cx);
                    }),
                ],
                cx,
            )
        },
        cx,
    );
}

/// Tests the server and keeps it. When that fails, the form opens with what is known.
fn add(app: AppType, url: String, key: String, cx: &mut App) {
    let client = cx.global::<Services>().client.clone();
    let draft = ServerDraft {
        id: None,
        app,
        name: app.name().to_owned(),
        base_url: url.clone(),
        api_key: Secret::Set(key.clone()),
        basic_user: None,
        basic_password: Secret::Keep,
        proxy: None,
        proxy_password: Secret::Keep,
        trust: Trust::System,
    };
    let saved = async move {
        client.probe(draft.clone()).await?;
        client.save_server(draft).await
    };
    shell::toast(format!("Connecting to {}", app.name()), cx);
    action::run(
        format!("connect {url}"),
        saved,
        move |saved, cx| match saved {
            Ok(server) => shell::open_server(server.id, cx),
            Err(error) => {
                shell::toast(error.to_string(), cx);
                crate::screens::server_edit::open_with_key(app, url, key, cx);
            }
        },
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str) -> Option<Link> {
        Some(Link::Server(ServerId(id.to_owned())))
    }

    #[test]
    fn server_links_keep_every_letter_of_the_id() {
        assert_eq!(
            parse("homelab://arr/server/a%20b%2Fc%2Bd%25"),
            server("a b/c+d%")
        );
        assert_eq!(parse("homelab://arr/server/a+b"), server("a+b"));
        assert_eq!(parse("homelab://arr/server/"), Some(Link::Home));
    }

    #[test]
    fn a_link_with_a_key_names_the_server() {
        let connect = |app, url: &str| {
            Some(Link::Connect {
                app,
                url: url.to_owned(),
                key: "k".to_owned(),
            })
        };
        assert_eq!(
            parse("homelab://arr/add?app=radarr&url=http%3A%2F%2Fnas%3A7878%2Fmovies%2F&apikey=k"),
            connect(AppType::Radarr, "http://nas:7878/movies")
        );
        assert_eq!(
            parse("https://media.example.org/radarr/api/v3/health?apikey=k"),
            connect(AppType::Radarr, "https://media.example.org/radarr")
        );
        assert_eq!(
            parse("https://sonarr.example.org/#apikey=k"),
            connect(AppType::Sonarr, "https://sonarr.example.org")
        );
    }

    #[test]
    fn other_links() {
        assert_eq!(parse("homelab://arr/queue"), Some(Link::Queue));
        assert_eq!(
            parse("homelab://arr/share?text=Dune%202021"),
            Some(Link::Share("Dune 2021".to_owned()))
        );
        assert_eq!(parse("javascript:alert(1)"), None);
        assert_eq!(
            parse("https://jellyfin.example.org/"),
            Some(Link::Page("https://jellyfin.example.org/".to_owned()))
        );
    }
}
