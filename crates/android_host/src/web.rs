//! Links and cookies, as far as they need no Android.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use model::{Error, Result, ServerId};

/// Turns `name=value` pairs into `Set-Cookie` values for `url`, with the attributes Pocket ID
/// gives them. A pair that brings its own attributes stays as it is.
pub(crate) fn set_cookie_values(url: &str, cookies: &[String]) -> Result<Vec<String>> {
    let secure = url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    cookies
        .iter()
        .map(|cookie| cookie.trim())
        .filter(|cookie| !cookie.is_empty())
        .map(|cookie| {
            if cookie.contains(['\n', '\r']) || !cookie.contains('=') {
                return Err(Error::Invalid("A stored session is damaged".into()));
            }
            if cookie.contains(';') {
                return Ok(cookie.to_owned());
            }
            if !secure && (cookie.starts_with("__Host-") || cookie.starts_with("__Secure-")) {
                return Err(Error::Invalid("This saved session needs HTTPS".into()));
            }
            let secure = if secure { "; Secure" } else { "" };
            Ok(format!("{cookie}; Path=/; HttpOnly; SameSite=Lax{secure}"))
        })
        .collect()
}

/// The server in a `homelab://arr/server/<id>` link.
pub(crate) fn server_in(link: &str) -> Option<ServerId> {
    let id = link.strip_prefix("homelab://arr/server/")?;
    let id = id.split(['/', '?', '#']).next()?;
    let id = decode(id)?;
    (!id.trim().is_empty()).then_some(ServerId(id))
}

/// Undoes percent encoding once. `None` when it is broken.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let high = char::from(rest.next()?).to_digit(16)?;
        let low = char::from(rest.next()?).to_digit(16)?;
        bytes.push(u8::try_from(high * 16 + low).ok()?);
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_get_the_attributes_of_a_session() {
        let pairs = [
            "__Host-access_token=a=b".to_owned(),
            " session=1 ".to_owned(),
        ];
        assert_eq!(
            set_cookie_values("https://id.example", &pairs).unwrap(),
            [
                "__Host-access_token=a=b; Path=/; HttpOnly; SameSite=Lax; Secure",
                "session=1; Path=/; HttpOnly; SameSite=Lax; Secure",
            ]
        );
        assert!(set_cookie_values("http://id.example", &pairs).is_err());
        assert!(set_cookie_values("https://id.example", &["a=1\nb=2".to_owned()]).is_err());
    }

    #[test]
    fn a_link_names_its_server() {
        let id = |link| server_in(link).map(|id| id.0);
        assert_eq!(
            id("homelab://arr/server/a%20b%2Bc").as_deref(),
            Some("a b+c")
        );
        assert_eq!(id("homelab://arr/server/x/queue").as_deref(), Some("x"));
        assert_eq!(id("homelab://arr/server/"), None);
        assert_eq!(id("homelab://arr/server/%2"), None);
        assert_eq!(id("https://example.com"), None);
    }
}
