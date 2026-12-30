//! What Django checks before a view: the host of a request (`ALLOWED_HOSTS`), and the token of a form (CSRF)
use std::sync::LazyLock;

use http::{Method, header};
use regex::Regex;

use crate::app::App;
use crate::auth;
use crate::web::Req;

pub const CSRF_COOKIE: &str = "csrftoken";
pub const CSRF_FIELD: &str = "csrfmiddlewaretoken";
const SECRET_LEN: usize = 32;
const CHARS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// `a, b,,c` -> [a, b, c]
pub fn list(text: &str) -> Vec<String> {
    text.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect()
}

/// The host without the port, in lower case. None if it does not look like a host
fn domain(host: &str) -> Option<String> {
    static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([a-z0-9.-]+|\[[a-f0-9]*:[a-f0-9.:]+\])(?::([0-9]+))?$").expect("regex"));
    let host = host.to_lowercase();
    let domain = HOST.captures(&host)?.get(1)?.as_str();
    Some(domain.strip_suffix('.').unwrap_or(domain).to_owned()).filter(|d| !d.is_empty())
}

/// `.example.com` is the domain with all its subdomains
fn is_same_domain(host: &str, pattern: &str) -> bool {
    match pattern.strip_prefix('.') {
        Some(base) => host == base || host.ends_with(pattern),
        None => host == pattern,
    }
}

/// An error is for the log
pub fn check_host(host: &str, allowed: &[String]) -> Result<(), String> {
    let Some(domain) = domain(host) else {
        return Err(format!("Invalid HTTP_HOST header: '{host}'. The domain name provided is not valid according to RFC 1034/1035."));
    };
    if allowed.iter().any(|pattern| pattern == "*" || is_same_domain(&domain, pattern)) {
        return Ok(());
    }
    Err(format!("Invalid HTTP_HOST header: '{host}'. You may need to add '{domain}' to ALLOWED_HOSTS."))
}

fn is_secret(text: &str) -> bool {
    text.len() == SECRET_LEN && text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The secret of the browser: from its cookie, or a new one
pub fn csrf_secret(req: &Req) -> (String, bool) {
    match req.cookie(CSRF_COOKIE).filter(|c| is_secret(c)) {
        Some(secret) => (secret, false),
        None => (auth::random_text(SECRET_LEN), true),
    }
}

pub fn csrf_cookie(secret: &str) -> String {
    format!("{CSRF_COOKIE}={secret}; Max-Age=31449600; Path=/; SameSite=Lax")
}

fn shift(text: &str, mask: &str, sign: usize) -> String {
    let at = |c: char| CHARS.find(c).unwrap_or(0);
    let len = CHARS.len();
    text.chars().zip(mask.chars()).filter_map(|(c, m)| CHARS.chars().nth((at(c) + sign * at(m)) % len)).collect()
}

/// The token of a form is different every time, so a compressed page does not give the secret away
pub fn csrf_token(secret: &str) -> String {
    let mask = auth::random_text(SECRET_LEN);
    format!("{mask}{}", shift(secret, &mask, 1))
}

/// Is it an address from `CSRF_TRUSTED_ORIGINS`?
fn is_trusted(trusted: &[String], origin: &str) -> bool {
    trusted.iter().any(|t| match t.split_once("://*") {
        Some((scheme, domain)) => origin.split_once("://").is_some_and(|(s, host)| s == scheme && is_same_domain(host, domain)),
        None => t == origin,
    })
}

/// Does the browser use HTTPS? The server itself gets plain HTTP from a proxy, which can hide it
pub fn is_https(trusted: &[String], req: &Req) -> bool {
    let is = |name: &'static str| req.header(http::HeaderName::from_static(name)).to_lowercase().starts_with("https");
    let host = req.header(header::HOST).to_lowercase();
    is("origin") || is("x-forwarded-proto") || is_trusted(trusted, &format!("https://{}", host.strip_suffix(":443").unwrap_or(&host)))
}

/// Is it a request of a page of this site, or not of a browser at all?
pub fn is_own_origin(app: &App, req: &Req) -> bool {
    let origin = req.header(header::ORIGIN).to_lowercase();
    let own = format!("http://{}", req.header(header::HOST).to_lowercase());
    origin.is_empty() || origin == own || is_trusted(&app.trusted_origins, &origin)
}

/// The same for a server without a login, where the origin is the only protection from the pages of other sites. A proxy can hide
/// that the browser uses HTTPS, so only the host counts
pub fn is_own_host(app: &App, req: &Req) -> bool {
    let origin = req.header(header::ORIGIN).to_lowercase();
    let host = req.header(header::HOST).to_lowercase();
    is_own_origin(app, req) || origin.split_once("://").is_some_and(|(_, o)| o == host)
}

/// An error is for the user
pub fn check_csrf(app: &App, req: &Req, form_token: &str) -> Result<(), &'static str> {
    if matches!(req.method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(());
    }
    if !is_own_origin(app, req) {
        return Err("Origin checking failed: add the origin to CSRF_TRUSTED_ORIGINS.");
    }
    let Some(secret) = req.cookie(CSRF_COOKIE).filter(|c| is_secret(c)) else { return Err("CSRF cookie not set.") };
    let token = if form_token.is_empty() { req.header(http::HeaderName::from_static("x-csrftoken")) } else { form_token };
    let token = match token.split_at_checked(SECRET_LEN) {
        Some((mask, rest)) if rest.len() == SECRET_LEN => shift(rest, mask, CHARS.len() - 1),
        _ => token.to_owned(),
    };
    let same: bool = subtle::ConstantTimeEq::ct_eq(token.as_bytes(), secret.as_bytes()).into();
    if same { Ok(()) } else { Err("CSRF token missing or incorrect.") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        let allowed = list("Example.com, .internal ,[::1],");
        for host in ["example.com", "EXAMPLE.com:8000", "example.com.", "internal", "a.b.internal", "[::1]:80"] {
            assert!(check_host(host, &allowed).is_ok(), "{host}");
        }
        for host in ["", "evil.com", "sub.example.com", "example.com.evil.com", "notinternal", "exa mple.com", "example.com:x", "a/b"] {
            assert!(check_host(host, &allowed).is_err(), "{host}");
        }
        assert!(check_host("anything", &list("*")).is_ok());
        assert!(check_host("any thing", &list("*")).is_err());
    }

    #[test]
    fn https() {
        let trusted = list("https://pt.example.com, https://*.example.org, http://plain.com");
        let is = |headers: &[(&'static str, &'static str)]| {
            let mut req = Req {
                method: Method::GET,
                path: String::new(),
                raw_query: String::new(),
                query: vec![],
                headers: http::HeaderMap::new(),
                body: bytes::Bytes::new(),
                address: String::new(),
            };
            for (name, value) in headers {
                req.headers.insert(*name, http::HeaderValue::from_static(value));
            }
            is_https(&trusted, &req)
        };
        for host in ["pt.example.com", "PT.example.com:443", "a.example.org"] {
            assert!(is(&[("host", host)]), "{host}");
        }
        for host in ["localhost:8033", "pt.example.com:8033", "plain.com", "example.com"] {
            assert!(!is(&[("host", host), ("origin", "http://x"), ("x-forwarded-proto", "http")]), "{host}");
        }
        assert!(is(&[("host", "web"), ("origin", "https://pt.example.com")]) && is(&[("x-forwarded-proto", "https")]));
    }

    #[test]
    fn tokens() {
        let secret = auth::random_text(SECRET_LEN);
        let token = csrf_token(&secret);
        assert_ne!(token, csrf_token(&secret));
        assert_eq!(shift(&token[32..], &token[..32], CHARS.len() - 1), secret);
    }
}
