//! The dashboard: a Homer configuration file, its banner and the favorites.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use http::{HeaderMap, HeaderValue, Method, header};
use model::{Banner, Dashboard, Error, Event, Link, Palette, Result, Service, ServiceGroup};
use tokio::sync::Notify;
use url::Url;
use yaml_rust2::{Yaml, YamlLoader};

use crate::core::{Core, blocking};
use crate::files;
use crate::lock;
use crate::net::{Reply, Request, Route};

#[derive(Default)]
pub struct Homer {
    shown: Mutex<Option<(Arc<Dashboard>, Option<Message>)>>,
    banner: Mutex<Option<Banner>>,
    /// Wakes the banner's task when the configuration changed.
    changed: Notify,
}

/// Where the banner comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    url: String,
    title: String,
    content: String,
    every: Duration,
}

const LIMIT: usize = 4 * 1024 * 1024;

/// A value as text, whatever YAML made of it: `title: 2024` is a title too.
fn text(value: &Yaml) -> Option<String> {
    let text = match value {
        Yaml::String(text) | Yaml::Real(text) => text.trim().to_owned(),
        Yaml::Integer(number) => number.to_string(),
        Yaml::Boolean(value) => value.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn list(value: &Yaml) -> &[Yaml] {
    value.as_vec().map_or(&[], Vec::as_slice)
}

/// Reads the configuration. What is missing or malformed is left out, and the rest shows.
pub fn parse(config: &str, base: &Url) -> Result<(Dashboard, Option<Message>)> {
    let broken = |detail: &str| Error::Unexpected {
        detail: detail.to_owned(),
    };
    let documents = YamlLoader::load_from_str(config.trim_start_matches('\u{feff}'))
        .map_err(|_| broken("the dashboard's configuration is not YAML"))?;
    let config = documents
        .first()
        .filter(|config| config.as_hash().is_some())
        .ok_or_else(|| broken("the dashboard's configuration is empty"))?;
    // Icons are relative to the page, which is above the folder of the configuration.
    let page = base.join("/").unwrap_or_else(|_| base.clone());
    let page = match base.path().split_once("/assets/") {
        Some((above, _)) => page.join(&format!("{above}/")).unwrap_or(page),
        None => page,
    };
    let address = |link: &str| page.join(link).map(String::from).unwrap_or(link.to_owned());
    let mut dashboard = Dashboard {
        title: text(&config["title"]).unwrap_or_else(|| "Dashboard".into()),
        subtitle: text(&config["subtitle"]),
        light: palette(&config["colors"]["light"]),
        dark: palette(&config["colors"]["dark"]),
        ..Dashboard::default()
    };
    for link in list(&config["links"]) {
        let Some(url) = text(&link["url"]) else {
            continue;
        };
        dashboard.links.push(Link {
            name: text(&link["name"]).unwrap_or_else(|| url.clone()),
            icon: text(&link["icon"]),
            url: address(&url),
        });
    }
    for group in list(&config["services"]) {
        let mut services = Vec::new();
        for item in list(&group["items"]) {
            let Some(url) = text(&item["url"]) else {
                continue;
            };
            let Some(name) = text(&item["name"]) else {
                continue;
            };
            services.push(Service {
                id: url.clone(),
                name,
                subtitle: text(&item["subtitle"]),
                tag: text(&item["tag"]),
                keywords: text(&item["keywords"]),
                logo: text(&item["logo"]).map(|logo| address(&logo)),
                url: address(&url),
            });
        }
        if !services.is_empty() {
            dashboard.groups.push(ServiceGroup {
                name: text(&group["name"]).unwrap_or_default(),
                icon: text(&group["icon"]),
                services,
            });
        }
    }
    let message = &config["message"];
    let every = message["refreshInterval"].as_i64().unwrap_or(10_000);
    let message = text(&message["url"]).map(|url| Message {
        url: address(&url),
        title: text(&message["mapping"]["title"]).unwrap_or_else(|| "title".into()),
        content: text(&message["mapping"]["content"]).unwrap_or_else(|| "value".into()),
        // Zero means "once" in Homer. A phone need not ask more than every five seconds.
        every: match every {
            ..=0 => Duration::from_secs(3600),
            every => Duration::from_millis(every as u64).max(Duration::from_secs(5)),
        },
    });
    Ok((dashboard, message))
}

fn palette(colors: &Yaml) -> Palette {
    let mut palette = Palette::new();
    for (name, value) in colors.as_hash().into_iter().flatten() {
        if let (Some(name), Some(color)) = (text(name), text(value).and_then(|c| color(&c))) {
            palette.insert(name, color);
        }
    }
    palette
}

/// Reads `#rgb`, `#rrggbb`, either with alpha, and `rgb()` or `rgba()`, as `0xRRGGBBAA`.
pub fn color(text: &str) -> Option<u32> {
    if let Some(digits) = text.strip_prefix('#') {
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let full: String = match digits.len() {
            3 | 4 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
            _ => digits.to_owned(),
        };
        let value = u32::from_str_radix(&full, 16).ok()?;
        return match full.len() {
            6 => Some(value << 8 | 0xff),
            8 => Some(value),
            _ => None,
        };
    }
    let lower = text.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?;
    let parts: Vec<f64> = inner
        .strip_suffix(')')?
        .split([',', ' ', '/'])
        .filter(|part| !part.is_empty())
        .map(|part| match part.strip_suffix('%') {
            Some(part) => part.parse::<f64>().map(|part| part / 100.0),
            None => part.parse(),
        })
        .collect::<Result<_, _>>()
        .ok()?;
    let ([red, green, blue], alpha) = match parts[..] {
        [red, green, blue] => ([red, green, blue], 1.0),
        [red, green, blue, alpha] => ([red, green, blue], alpha),
        _ => return None,
    };
    let byte = |value: f64| value.round().clamp(0.0, 255.0) as u32;
    Some(byte(red) << 24 | byte(green) << 16 | byte(blue) << 8 | byte(alpha * 255.0))
}

fn banner(body: &[u8], message: &Message) -> Option<Banner> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let field = |name: &str| {
        let text = match value.get(name)? {
            serde_json::Value::String(text) => text.trim().to_owned(),
            serde_json::Value::Number(number) => number.to_string(),
            _ => return None,
        };
        (!text.is_empty()).then_some(text)
    };
    let banner = Banner {
        title: field(&message.title),
        content: field(&message.content),
    };
    (banner.title.is_some() || banner.content.is_some()).then_some(banner)
}

impl Core {
    /// Reads a public address, through the global proxy.
    pub async fn fetch_public(&self, route: &Route, url: Url, limit: usize) -> Result<Reply> {
        let mut url = url;
        for _ in 0..5 {
            let mut headers = HeaderMap::new();
            headers.insert(header::USER_AGENT, HeaderValue::from_static("Homelab/2.0"));
            let request = Request {
                method: Method::GET,
                url: url.clone(),
                headers,
                body: Default::default(),
                wait: Duration::from_secs(20),
                limit,
            };
            let reply = self.net.send(route, request).await.map_err(|f| f.error)?;
            if reply.status.is_success() {
                return Ok(reply);
            }
            let next = reply
                .headers
                .get(header::LOCATION)
                .filter(|_| reply.status.is_redirection())
                .and_then(|place| url.join(place.to_str().ok()?).ok());
            match next {
                // A page that was private must not come back over an open line.
                Some(next) if next.scheme() == "https" || url.scheme() == "http" => url = next,
                _ => return Err(crate::core::rejection(&reply, "")),
            }
        }
        Err(Error::Unexpected {
            detail: "too many redirects".into(),
        })
    }

    fn homer_file(&self) -> std::path::PathBuf {
        self.images.folder().join("dashboard.yml")
    }

    /// Shows the stored configuration after a start. Blocks.
    pub fn load_dashboard(&self) {
        let Ok(config) = std::fs::read_to_string(self.homer_file()) else {
            return;
        };
        let Ok(base) = Url::parse(&self.options.dashboard_url) else {
            return;
        };
        if let Ok((dashboard, message)) = parse(&config, &base) {
            *lock(&self.homer.shown) = Some((Arc::new(dashboard), message));
        }
    }

    pub fn dashboard(&self) -> Option<Arc<Dashboard>> {
        lock(&self.homer.shown)
            .as_ref()
            .map(|(shown, _)| shown.clone())
    }

    pub fn banner(&self) -> Option<Banner> {
        lock(&self.homer.banner).clone()
    }

    pub async fn refresh_dashboard(self: Arc<Self>) -> Result<Arc<Dashboard>> {
        match self.load_config().await {
            Ok(dashboard) => Ok(dashboard),
            Err(error) => {
                let mut shown = lock(&self.homer.shown);
                let Some((dashboard, _)) = &mut *shown else {
                    return Err(error);
                };
                let was = dashboard.offline;
                if !was {
                    *dashboard = Arc::new(Dashboard {
                        offline: true,
                        ..Dashboard::clone(dashboard)
                    });
                }
                let dashboard = dashboard.clone();
                drop(shown);
                if !was {
                    self.emit(Event::Dashboard);
                }
                Ok(dashboard)
            }
        }
    }

    async fn load_config(self: &Arc<Self>) -> Result<Arc<Dashboard>> {
        let base = Url::parse(&self.options.dashboard_url)
            .map_err(|_| Error::Invalid("The dashboard's address is not valid".into()))?;
        let route = self.global_route().await?;
        let reply = self.fetch_public(&route, base.clone(), LIMIT).await?;
        let core = self.clone();
        blocking(move || {
            let config = String::from_utf8_lossy(&reply.body).into_owned();
            let (dashboard, message) = parse(&config, &base)?;
            let dashboard = Arc::new(dashboard);
            let fresh = Some((dashboard.clone(), message));
            let changed = {
                let mut shown = lock(&core.homer.shown);
                let changed = *shown != fresh;
                *shown = fresh;
                changed
            };
            if changed {
                // Without room on the disk only the offline copy is missing.
                files::replace(&core.homer_file(), config.as_bytes()).ok();
                core.homer.changed.notify_one();
                core.emit(Event::Dashboard);
            }
            Ok(dashboard)
        })
        .await
    }

    /// Asks for the banner while the app is on screen.
    pub async fn keep_banner(self: Arc<Self>) {
        let mut visible = self.visible.subscribe();
        loop {
            if visible.wait_for(|visible| *visible).await.is_err() {
                return;
            }
            let message = lock(&self.homer.shown)
                .as_ref()
                .and_then(|(_, message)| message.clone());
            let pause = match &message {
                Some(message) => {
                    self.load_banner(message).await;
                    message.every
                }
                None => Duration::from_secs(3600),
            };
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = self.homer.changed.notified() => {}
                _ = visible.wait_for(|visible| !visible) => {}
            }
        }
    }

    async fn load_banner(self: &Arc<Self>, message: &Message) {
        let Ok(url) = Url::parse(&message.url) else {
            return;
        };
        let Ok(route) = self.global_route().await else {
            return;
        };
        // A failure keeps the last banner. An answer without one removes it.
        let Ok(reply) = self.fetch_public(&route, url, LIMIT).await else {
            return;
        };
        let fresh = banner(&reply.body, message);
        let changed = {
            let mut shown = lock(&self.homer.banner);
            let changed = *shown != fresh;
            *shown = fresh;
            changed
        };
        if changed {
            self.emit(Event::Dashboard);
        }
    }

    pub async fn toggle_favorite(self: Arc<Self>, id: String) -> Result<()> {
        let id = id.trim().to_owned();
        if id.is_empty() {
            return Ok(());
        }
        let core = self.clone();
        blocking(move || {
            core.state.change(|state| {
                let count = state.favorites.len();
                state.favorites.retain(|known| *known != id);
                if state.favorites.len() == count {
                    state.favorites.push(id);
                }
                Ok(())
            })
        })
        .await?;
        self.emit(Event::Dashboard);
        self.publish_glance();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r##"
title: 2024
subtitle: "Home"
colors:
  light: { highlight-primary: "#3367d6", card-shadow: "rgba(0, 0, 0, 0.1)", text: "#abc", link: nonsense }
  dark: "not a map"
message:
  url: /message
  mapping: { title: 'headline' }
  refreshInterval: 100
links:
  - { name: Status, icon: "fas fa-chart-line", url: "https://status.example/" }
  - { name: Broken }
  - nonsense
services:
  - name: Media
    icon: fas fa-play
    items:
      - { name: Jellyfin, logo: "assets/icons/j.svg", url: " https://home.example/jellyfin ", target: _blank }
      - { name: "No address" }
      - { url: "https://no.name" }
      - 7
      - { name: Local, url: /local, logo: "https://cdn.example/x.svg", tag: 5 }
  - name: Empty
    items: []
  - items:
      - { name: Alone, url: "https://alone.example" }
"##;

    #[test]
    fn a_broken_entry_costs_only_itself() {
        let base = Url::parse("https://home.example/assets/config.yml").expect("url");
        let (dashboard, message) = parse(CONFIG, &base).expect("parses");
        assert_eq!(dashboard.title, "2024");
        assert_eq!(dashboard.links.len(), 1);
        assert_eq!(dashboard.groups.len(), 2);
        let media = &dashboard.groups[0];
        assert_eq!(media.services.len(), 2);
        assert_eq!(media.services[0].id, "https://home.example/jellyfin");
        let logo = media.services[0].logo.as_deref();
        assert_eq!(logo, Some("https://home.example/assets/icons/j.svg"));
        assert_eq!(media.services[1].url, "https://home.example/local");
        assert_eq!(media.services[1].tag.as_deref(), Some("5"));
        assert_eq!(dashboard.light["highlight-primary"], 0x3367_d6ff);
        assert_eq!(dashboard.light["card-shadow"], 0x0000_001a);
        assert_eq!(dashboard.light["text"], 0xaabb_ccff);
        assert_eq!(dashboard.light.len(), 3);
        assert!(dashboard.dark.is_empty());
        let message = message.expect("a banner");
        assert_eq!(message.url, "https://home.example/message");
        assert_eq!(message.every, Duration::from_secs(5));
        let shown = banner(b"{\"headline\":\"Hi\",\"value\":3}", &message).expect("banner");
        assert_eq!(
            (shown.title.as_deref(), shown.content.as_deref()),
            (Some("Hi"), Some("3"))
        );
        assert_eq!(banner(b"{}", &message), None);
        assert_eq!(banner(b"<html>", &message), None);
    }

    #[test]
    fn what_is_no_configuration_is_an_error() {
        let base = Url::parse("https://home.example/assets/config.yml").expect("url");
        for text in ["", "just text", "a: [", "<!doctype html><html></html>"] {
            assert!(parse(text, &base).is_err(), "{text}");
        }
    }

    #[test]
    fn a_page_in_a_folder_keeps_its_folder() {
        let base = Url::parse("https://x.example/home/assets/config.yml").expect("url");
        let config = "services: [{items: [{name: a, url: b, logo: assets/a.png}]}]";
        let (dashboard, _) = parse(config, &base).expect("parses");
        let logo = dashboard.groups[0].services[0].logo.as_deref();
        assert_eq!(logo, Some("https://x.example/home/assets/a.png"));
    }
}
