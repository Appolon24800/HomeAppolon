//! The addresses people type or paste, and which server a link belongs to.

use model::{AppType, Error, Result, ServerId};
use url::{Host, Url};

fn invalid(text: &str) -> Error {
    Error::Invalid(text.to_owned())
}

/// Pages of the web interfaces. An address copied from the browser ends in one of them, and the
/// server's own address is what comes before.
fn pages(app: AppType) -> &'static [&'static str] {
    match app {
        AppType::Radarr => &[
            "movie",
            "add",
            "collections",
            "calendar",
            "activity",
            "wanted",
        ],
        AppType::Sonarr => &[
            "series",
            "add",
            "serieseditor",
            "seasonpass",
            "calendar",
            "activity",
            "wanted",
        ],
        AppType::Lidarr => &[
            "artist",
            "album",
            "add",
            "albumstudio",
            "calendar",
            "activity",
            "wanted",
        ],
        AppType::Prowlarr => &["indexers", "history", "search"],
        AppType::Bazarr => &["series", "movies", "wanted", "history", "blacklist"],
    }
}

const SHARED_PAGES: [&str; 11] = [
    "settings",
    "system",
    "login",
    "logout",
    "api",
    "signalr",
    "ping",
    "feed",
    "content",
    "initialize.json",
    "index.html",
];

fn parse(text: &str) -> Result<Url> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid("Enter the server's address"));
    }
    if text
        .chars()
        .any(|letter| letter.is_whitespace() || letter.is_control())
    {
        return Err(invalid("The address holds a space"));
    }
    let full = if text.contains("://") {
        text.to_owned()
    } else if text.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("http://[{text}]")
    } else {
        format!("http://{text}")
    };
    let url = Url::parse(&full).map_err(|_| invalid("The address is not valid"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("The address must start with http:// or https://"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(
            "Enter the login in its own fields, not in the address",
        ));
    }
    Ok(url)
}

/// A server's address from what the user typed: scheme, host, port and path prefix, without a
/// slash at the end.
pub fn normalize(text: &str, app: AppType) -> Result<String> {
    let mut url = parse(text)?;
    url.set_query(None);
    url.set_fragment(None);
    let parts: Vec<&str> = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let named = parts
        .iter()
        .rposition(|part| part.eq_ignore_ascii_case(app.slug()));
    let cut = match named {
        Some(at) => at + 1,
        None => {
            let page = |part: &&str| {
                let part = part.to_ascii_lowercase();
                SHARED_PAGES.contains(&part.as_str()) || pages(app).contains(&part.as_str())
            };
            parts.iter().position(page).unwrap_or(parts.len())
        }
    };
    let path = parts.get(..cut).unwrap_or_default().join("/");
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// `path` below a server's address, with each pair of the query encoded once.
pub fn join(base: &str, path: &str, query: &[(String, String)]) -> Result<Url> {
    let base = base.trim_end_matches('/');
    let mut url = Url::parse(&format!("{base}/{}", path.trim_start_matches('/')))
        .map_err(|_| invalid("The address is not valid"))?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

pub fn same_origin(one: &Url, other: &Url) -> bool {
    one.scheme() == other.scheme()
        && one.host() == other.host()
        && one.port_or_known_default() == other.port_or_known_default()
}

/// Whether a server's key may go to `url`: the same origin and below the same path.
pub fn is_below(url: &Url, base: &Url) -> bool {
    same_origin(url, base) && below(url.path(), base.path())
}

fn below(path: &str, base: &str) -> bool {
    let base = base.trim_end_matches('/');
    path.strip_prefix(base)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

const LINK: &str = "homelab://arr/server/";

/// The link that opens a server, for notifications and widgets.
pub fn server_link(id: &ServerId) -> String {
    format!("{LINK}{}", api::segment(&id.0))
}

/// The server a `homelab://arr/server/...` link names.
pub fn linked_server(link: &str) -> Option<ServerId> {
    let link = link.trim();
    let start = link.get(..LINK.len())?;
    if !start.eq_ignore_ascii_case(LINK) {
        return None;
    }
    let id = link.get(LINK.len()..)?;
    if id.is_empty() || id.contains(['/', '?', '#']) {
        return None;
    }
    decode(id).filter(|id| !id.trim().is_empty()).map(ServerId)
}

/// Percent-decodes text once. A plus stays a plus.
pub fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            let digits = std::str::from_utf8(&digits).ok()?;
            if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(digits, 16).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

/// The server whose address is the longest prefix of `url`. An exact origin wins. Otherwise a
/// server with a path matches the same host over the other scheme, or without its port, because
/// a dashboard often links the public name of a server that is configured by its local port.
pub fn match_server<'a>(
    url: &str,
    servers: impl Iterator<Item = (&'a ServerId, &'a str)>,
) -> Option<ServerId> {
    if let Some(id) = linked_server(url) {
        let mut servers = servers;
        return servers.any(|(known, _)| *known == id).then_some(id);
    }
    let url = Url::parse(url.trim()).ok()?;
    url.host()?;
    let mut best: Option<(bool, usize, &ServerId)> = None;
    for (id, base) in servers {
        let Ok(base) = Url::parse(base) else { continue };
        let exact = is_below(&url, &base);
        let prefix = base.path().trim_end_matches('/');
        let ports = url.port().is_none() || base.port().is_none() || url.port() == base.port();
        let web = matches!(url.scheme(), "http" | "https");
        let loose = web
            && !prefix.is_empty()
            && url.host() == base.host()
            && ports
            && below(url.path(), prefix);
        if !exact && !loose {
            continue;
        }
        let found = (exact, prefix.len(), id);
        if best.is_none_or(|(exact, length, _)| (found.0, found.1) > (exact, length)) {
            best = Some(found);
        }
    }
    best.map(|(_, _, id)| id.clone())
}

/// What a link says about a server to connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerHint {
    pub app: AppType,
    pub base_url: String,
    pub api_key: Option<String>,
}

const KEY_NAMES: [&str; 3] = ["apikey", "api_key", "x-api-key"];

/// Reads `homelab://arr?app=radarr&url=...&apikey=...`, the address of a server's web interface,
/// and an API address with its key.
pub fn server_hint(link: &str) -> Option<ServerHint> {
    let url = Url::parse(link.trim()).ok()?;
    let own = url.scheme() == "homelab" && url.host_str()?.eq_ignore_ascii_case("arr");
    if !own && !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.into_owned()))
        .collect();
    let after = url.fragment().unwrap_or_default();
    let after = after.split_once('?').map_or(after, |(_, query)| query);
    pairs.extend(
        url::form_urlencoded::parse(after.as_bytes())
            .map(|(name, value)| (name.to_ascii_lowercase(), value.into_owned())),
    );
    let find = |names: &[&str]| {
        let mut pairs = pairs.iter();
        pairs
            .find(|(name, value)| names.contains(&name.as_str()) && !value.trim().is_empty())
            .map(|(_, value)| value.trim().to_owned())
    };
    let target = match find(&["url", "server", "base"]) {
        Some(target) => target,
        None if own => return None,
        None => link.trim().to_owned(),
    };
    let app = find(&["app", "type"])
        .and_then(|name| AppType::from_slug(&name))
        .or_else(|| app_of(&target))?;
    Some(ServerHint {
        app,
        base_url: normalize(&target, app).ok()?,
        api_key: find(&KEY_NAMES),
    })
}

/// The application that a host name or a path names, as in `radarr.example.com` or
/// `example.com/radarr`.
pub fn app_of(url: &str) -> Option<AppType> {
    let url = parse(url).ok()?;
    let host = match url.host()? {
        Host::Domain(name) => name.split('.').collect(),
        _ => Vec::new(),
    };
    let mut names = host.into_iter().chain(url.path().split('/'));
    names.find_map(AppType::from_slug)
}
