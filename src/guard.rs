//! Who may use the dashboard.
//!
//! The page can release apps, start servers and read files, so three things are checked:
//!
//! - every request to `/api` carries the access token of this run. The page sends it in a header,
//!   not in a cookie, so another web page that is open in the same browser cannot make use of it,
//!   and neither can another user of this machine who finds the port;
//! - the `Host` header is a numeric address, `localhost` or a name given with `--allow-host`: a
//!   web site that points its own name at this address (DNS rebinding) is refused;
//! - a request that a page of another origin makes is refused.

use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};

/// The fewest characters of a token that the user chooses.
pub const SHORTEST_TOKEN: usize = 16;

/// The checks on a request.
#[derive(Clone, Debug)]
pub struct Guard {
    token: String,
    hosts: Vec<String>,
}

/// Why a request is refused.
pub type Refusal = (StatusCode, &'static str);

impl Guard {
    /// Accept the requests with `token`, to a numeric address, to `localhost` or to one of `hosts`.
    pub fn new(token: String, hosts: Vec<String>) -> Guard {
        Guard { token, hosts }
    }

    /// Check a request for the page itself, which holds no data.
    pub fn check_page(&self, headers: &HeaderMap) -> Result<(), Refusal> {
        let host = text(headers, header::HOST).unwrap_or_default();
        if self.is_known(host) {
            Ok(())
        } else {
            Err((
                StatusCode::MISDIRECTED_REQUEST,
                "This name is not one of the dashboard. If it should be, start capio-tools with \
                 --allow-host and the name.",
            ))
        }
    }

    /// Check a request for data, or for an action.
    pub fn check_api(&self, headers: &HeaderMap) -> Result<(), Refusal> {
        self.check_page(headers)?;
        let foreign = (
            StatusCode::FORBIDDEN,
            "The request comes from another page.",
        );
        if let Some(origin) = headers.get(header::ORIGIN) {
            let origin = origin.to_str().unwrap_or_default();
            let origin = origin
                .strip_prefix("http://")
                .or_else(|| origin.strip_prefix("https://"));
            if origin != text(headers, header::HOST) {
                return Err(foreign);
            }
        }
        let site = HeaderName::from_static("sec-fetch-site");
        if !matches!(text(headers, site), None | Some("same-origin" | "none")) {
            return Err(foreign);
        }
        let given = text(headers, header::AUTHORIZATION).and_then(|v| v.strip_prefix("Bearer "));
        if given.is_some_and(|given| equal(given, &self.token)) {
            Ok(())
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                "The access token is missing or wrong.",
            ))
        }
    }

    /// Whether `host`, with or without a port, is a name of the dashboard.
    fn is_known(&self, host: &str) -> bool {
        if host.parse::<std::net::SocketAddr>().is_ok() {
            return true;
        }
        let name = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        };
        let name = name.trim_end_matches('.');
        let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']'));
        bare.unwrap_or(name).parse::<std::net::IpAddr>().is_ok()
            || name.eq_ignore_ascii_case("localhost")
            || self.hosts.iter().any(|h| h.eq_ignore_ascii_case(name))
    }
}

fn text(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

/// Whether two texts are equal, in a time that does not tell where they differ.
fn equal(one: &str, other: &str) -> bool {
    let differences = one.bytes().zip(other.bytes()).map(|(a, b)| a ^ b);
    one.len() == other.len() && differences.fold(0, |all, d| all | d) == 0
}

/// A token that nobody can guess.
pub fn new_token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What a page of the manual may load. Doxygen writes scripts and styles in its pages. They come from
/// the sources of CAPIO; still, they can send nothing, and only the dashboard can frame them.
pub const MANUAL_POLICY: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; \
     form-action 'none'; frame-ancestors 'self'; base-uri 'none'";

/// The headers that every response has, unless it has its own: the page loads and sends nothing
/// outside its own origin, no other page can frame it, and nothing is stored.
pub fn protect(headers: &mut HeaderMap) {
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
             img-src 'self'; frame-src 'self'; form-action 'none'; frame-ancestors 'none'; \
             base-uri 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
    ] {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let pair = |(name, value): &(&'static str, &str)| {
            (HeaderName::from_static(name), value.parse().unwrap())
        };
        pairs.iter().map(pair).collect()
    }

    #[test]
    fn only_the_names_of_the_dashboard_are_hosts() {
        let guard = Guard::new("t".into(), vec!["login.example.org".into()]);
        for host in [
            "127.0.0.1:7780",
            "localhost:8080",
            "LOCALHOST",
            "[::1]:7780",
            "10.0.0.7",
            "login.example.org:7780",
        ] {
            assert!(guard.is_known(host), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "localhost.evil.example:7780",
            "127.0.0.1.evil.example",
        ] {
            assert!(!guard.is_known(host), "{host}");
        }
    }

    #[test]
    fn a_request_needs_the_token_and_the_same_origin() {
        let guard = Guard::new("secret".into(), Vec::new());
        let check = |more: &[(&'static str, &str)]| {
            let mut all = headers(&[("host", "localhost:1")]);
            all.extend(headers(more));
            guard.check_api(&all).map_err(|(status, _)| status.as_u16())
        };
        let good = ("authorization", "Bearer secret");
        assert_eq!(check(&[good]), Ok(()));
        assert_eq!(check(&[good, ("origin", "http://localhost:1")]), Ok(()));
        assert_eq!(check(&[]), Err(401));
        assert_eq!(check(&[("authorization", "Bearer secreT")]), Err(401));
        assert_eq!(check(&[("authorization", "Bearer ")]), Err(401));
        assert_eq!(check(&[good, ("origin", "http://localhost:2")]), Err(403));
        assert_eq!(check(&[good, ("origin", "null")]), Err(403));
        assert_eq!(check(&[good, ("sec-fetch-site", "cross-site")]), Err(403));
        assert_eq!(check(&[good, ("sec-fetch-site", "same-origin")]), Ok(()));
    }

    #[test]
    fn a_token_is_long_and_new_each_time() {
        let (one, two) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(one.len(), 64);
        assert_ne!(one, two);
    }
}
