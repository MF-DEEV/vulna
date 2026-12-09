//! Upstream servers and path-prefix routing.

use std::{fmt, sync::Arc};

use http::{
    Uri,
    uri::{Authority, PathAndQuery, Scheme},
};
use vulna_core::UpstreamConfig;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UpstreamError {
    #[error("upstream `{name}`: invalid url `{url}`: {reason}")]
    Url {
        name: String,
        url: String,
        reason: String,
    },
    #[error("upstream `{name}`: prefix `{prefix}` must start with `/`")]
    Prefix { name: String, prefix: String },
    #[error("upstream `{name}`: url must not contain a query or fragment")]
    Query { name: String },
    #[error("upstream `{name}`: credentials in the url are not supported")]
    Userinfo { name: String },
    #[error("upstreams `{first}` and `{second}` share the prefix `{prefix}`")]
    DuplicatePrefix {
        first: String,
        second: String,
        prefix: String,
    },
    #[error("no upstream configured")]
    Empty,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Upstream {
    name: Arc<str>,
    scheme: Scheme,
    authority: Authority,
    /// Path from the upstream URL, without a trailing slash (`""` for the root).
    base_path: String,
    /// Normalized prefix: `/` or `/segment[/segment...]` without a trailing slash.
    prefix: String,
    strip_prefix: bool,
}

impl fmt::Debug for Upstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Upstream")
            .field("name", &self.name)
            .field("url", &self.url())
            .field("prefix", &self.prefix)
            .field("strip_prefix", &self.strip_prefix)
            .finish_non_exhaustive()
    }
}

impl Upstream {
    pub fn from_config(config: &UpstreamConfig) -> Result<Self, UpstreamError> {
        let url_error = |reason: String| UpstreamError::Url {
            name: config.name.clone(),
            url: config.url.clone(),
            reason,
        };
        let uri: Uri = config
            .url
            .trim()
            .parse()
            .map_err(|e: http::uri::InvalidUri| url_error(e.to_string()))?;
        let scheme = uri
            .scheme()
            .filter(|s| **s == Scheme::HTTP || **s == Scheme::HTTPS)
            .cloned()
            .ok_or_else(|| url_error("scheme must be http or https".into()))?;
        let authority = uri
            .authority()
            .cloned()
            .ok_or_else(|| url_error("missing host".into()))?;
        if authority.as_str().contains('@') {
            return Err(UpstreamError::Userinfo {
                name: config.name.clone(),
            });
        }
        if uri.query().is_some() || config.url.contains('#') {
            return Err(UpstreamError::Query {
                name: config.name.clone(),
            });
        }

        let prefix = config.prefix.trim();
        if !prefix.starts_with('/') {
            return Err(UpstreamError::Prefix {
                name: config.name.clone(),
                prefix: config.prefix.clone(),
            });
        }
        let prefix = match prefix.trim_end_matches('/') {
            "" => "/".to_owned(),
            p => p.to_owned(),
        };

        Ok(Self {
            name: config.name.as_str().into(),
            scheme,
            authority,
            base_path: uri.path().trim_end_matches('/').to_owned(),
            prefix,
            strip_prefix: config.strip_prefix,
        })
    }

    #[must_use]
    pub fn name(&self) -> &Arc<str> {
        &self.name
    }

    #[must_use]
    pub fn authority(&self) -> &Authority {
        &self.authority
    }

    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    #[must_use]
    pub fn url(&self) -> String {
        format!("{}://{}{}", self.scheme, self.authority, self.base_path)
    }

    /// Turns an absolute or scheme-relative URL on this upstream (a
    /// redirect's `Location`, say) into the path a client should ask the
    /// proxy for. On a loopback upstream, any loopback name for it counts
    /// (`127.0.0.1` for `localhost`). `None` when it points elsewhere, outside
    /// the upstream's base path, or at a path that would read as another host
    /// once relative (`//host`).
    #[must_use]
    pub fn localize(&self, url: &str) -> Option<String> {
        let rest = if let Some(rest) = url.strip_prefix("//") {
            rest
        } else {
            let (scheme, rest) = url.split_once("://")?;
            if !scheme.eq_ignore_ascii_case(self.scheme.as_str()) {
                return None;
            }
            rest
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, rest) = rest.split_at(end);
        if !same_authority(authority, &self.scheme, &self.authority) {
            return None;
        }
        let rest = match rest.strip_prefix(self.base_path.as_str()) {
            Some(after) if self.base_path.is_empty() || after.is_empty() => after,
            Some(after) if after.starts_with(['/', '?', '#']) => after,
            _ => return None,
        };
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        if self.strip_prefix && self.prefix != "/" {
            Some(format!("{}/{rest}", self.prefix))
        } else if rest.starts_with(['/', '\\']) || rest.contains(['\t', '\n', '\r']) {
            // `//host/...` (browsers read `/\` the same way, and drop tabs and
            // line breaks first) would point at another host once relative;
            // the absolute URL stays as it is.
            None
        } else {
            Some(format!("/{rest}"))
        }
    }

    /// Whether requests to this upstream would come back to `addr`, the
    /// address Vulna itself listens on.
    #[must_use]
    pub fn is_served_at(&self, addr: std::net::SocketAddr) -> bool {
        let default = if self.scheme == Scheme::HTTPS {
            443
        } else {
            80
        };
        if self.authority.port_u16().unwrap_or(default) != addr.port() {
            return false;
        }
        let host = self.authority.host();
        if is_loopback_host(host) {
            return addr.ip().is_loopback() || addr.ip().is_unspecified();
        }
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip == addr.ip() || addr.ip().is_unspecified())
    }

    fn matches(&self, path: &str) -> bool {
        self.prefix == "/"
            || path
                .strip_prefix(self.prefix.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// Builds the upstream URI for a request URI that this upstream matched.
    #[must_use]
    pub fn target(&self, uri: &Uri) -> Uri {
        let mut path = uri.path();
        if self.strip_prefix && self.prefix != "/" {
            path = path.strip_prefix(self.prefix.as_str()).unwrap_or(path);
        }
        let mut target = String::with_capacity(self.base_path.len() + path.len() + 32);
        target.push_str(&self.base_path);
        if !path.starts_with('/') {
            target.push('/');
        }
        target.push_str(path);
        if let Some(query) = uri.query() {
            target.push('?');
            target.push_str(query);
        }

        let path_and_query =
            PathAndQuery::try_from(target).unwrap_or_else(|_| PathAndQuery::from_static("/"));
        Uri::builder()
            .scheme(self.scheme.clone())
            .authority(self.authority.clone())
            .path_and_query(path_and_query)
            .build()
            .expect("scheme, authority and path are individually valid")
    }
}

/// Whether `authority` (from a URL with `scheme`) names `ours`, with the
/// scheme's default port spelled out or left out.
fn same_authority(authority: &str, scheme: &Scheme, ours: &Authority) -> bool {
    let Ok(theirs) = authority.parse::<Authority>() else {
        return false;
    };
    let default = if *scheme == Scheme::HTTPS { 443 } else { 80 };
    let host = theirs.host().eq_ignore_ascii_case(ours.host())
        || (is_loopback_host(theirs.host()) && is_loopback_host(ours.host()));
    host && theirs.port_u16().unwrap_or(default) == ours.port_u16().unwrap_or(default)
}

/// `localhost` and loopback addresses, which all reach this machine.
fn is_loopback_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// All upstreams, ordered so that the longest prefix wins.
#[derive(Clone, Debug)]
pub struct Upstreams {
    upstreams: Vec<Upstream>,
}

impl Upstreams {
    pub fn new(configs: &[UpstreamConfig]) -> Result<Self, UpstreamError> {
        if configs.is_empty() {
            return Err(UpstreamError::Empty);
        }
        let mut upstreams = configs
            .iter()
            .map(Upstream::from_config)
            .collect::<Result<Vec<_>, _>>()?;
        for (i, upstream) in upstreams.iter().enumerate() {
            if let Some(first) = upstreams[..i].iter().find(|u| u.prefix == upstream.prefix) {
                return Err(UpstreamError::DuplicatePrefix {
                    first: first.name.to_string(),
                    second: upstream.name.to_string(),
                    prefix: upstream.prefix.clone(),
                });
            }
        }
        upstreams.sort_by_key(|u| std::cmp::Reverse(u.prefix.len()));
        Ok(Self { upstreams })
    }

    #[must_use]
    pub fn route(&self, path: &str) -> Option<&Upstream> {
        self.upstreams.iter().find(|u| u.matches(path))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Upstream> {
        self.upstreams.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(name: &str, url: &str, prefix: &str, strip: bool) -> UpstreamConfig {
        UpstreamConfig {
            name: name.into(),
            url: url.into(),
            prefix: prefix.into(),
            strip_prefix: strip,
        }
    }

    fn target(u: &Upstream, uri: &str) -> String {
        u.target(&uri.parse().unwrap()).to_string()
    }

    #[test]
    fn longest_prefix_wins_on_segment_boundaries() {
        let ups = Upstreams::new(&[
            cfg("api", "http://localhost:3000", "/", false),
            cfg("auth", "http://localhost:4000", "/auth/", false),
        ])
        .unwrap();
        assert_eq!(&**ups.route("/auth").unwrap().name(), "auth");
        assert_eq!(&**ups.route("/auth/login").unwrap().name(), "auth");
        assert_eq!(&**ups.route("/authors").unwrap().name(), "api");
        assert_eq!(&**ups.route("/").unwrap().name(), "api");
    }

    #[test]
    fn no_route_without_a_root_upstream() {
        let ups = Upstreams::new(&[cfg("auth", "http://a", "/auth", false)]).unwrap();
        assert!(ups.route("/other").is_none());
    }

    #[test]
    fn builds_target_uris() {
        let plain = Upstream::from_config(&cfg("a", "http://localhost:3000", "/", false)).unwrap();
        assert_eq!(
            target(&plain, "/api/x?y=1"),
            "http://localhost:3000/api/x?y=1"
        );

        let based =
            Upstream::from_config(&cfg("a", "https://api.example.com/v1/", "/", false)).unwrap();
        assert_eq!(target(&based, "/users"), "https://api.example.com/v1/users");
        assert_eq!(based.url(), "https://api.example.com/v1");

        let stripped = Upstream::from_config(&cfg("a", "http://h:1/base", "/auth", true)).unwrap();
        assert_eq!(
            target(&stripped, "/auth/login?n=2"),
            "http://h:1/base/login?n=2"
        );
        assert_eq!(target(&stripped, "/auth"), "http://h:1/base/");

        let kept = Upstream::from_config(&cfg("a", "http://h:1", "/auth", false)).unwrap();
        assert_eq!(target(&kept, "/auth/login"), "http://h:1/auth/login");
    }

    #[test]
    fn localizes_urls_on_the_upstream() {
        let root = Upstream::from_config(&cfg("w", "http://localhost:5173", "/", false)).unwrap();
        let local = |u: &Upstream, url: &str| u.localize(url);
        assert_eq!(
            local(&root, "http://localhost:5173/login?next=%2F#top").as_deref(),
            Some("/login?next=%2F#top")
        );
        assert_eq!(local(&root, "HTTP://LocalHost:5173").as_deref(), Some("/"));
        assert_eq!(
            local(&root, "http://localhost:5173?a=1").as_deref(),
            Some("/?a=1")
        );
        assert_eq!(local(&root, "https://localhost:5173/x"), None);
        assert_eq!(local(&root, "http://localhost:5174/x"), None);
        assert_eq!(local(&root, "http://example.com/x"), None);
        assert_eq!(local(&root, "/already/relative"), None);
        assert_eq!(
            local(&root, "//localhost:5173/next").as_deref(),
            Some("/next")
        );
        assert_eq!(local(&root, "//example.com:5173/next"), None);
        // Other names for this machine reach the same server.
        assert_eq!(
            local(&root, "http://127.0.0.1:5173/next").as_deref(),
            Some("/next")
        );
        assert_eq!(
            local(&root, "http://[::1]:5173/next").as_deref(),
            Some("/next")
        );
        assert_eq!(local(&root, "http://127.0.0.1:5174/next"), None);
        let remote = Upstream::from_config(&cfg("w", "http://10.0.0.2:80", "/", false)).unwrap();
        assert_eq!(local(&remote, "http://127.0.0.1/next"), None);
        // A path that starts with `//` (or `/\`, which browsers read the same
        // way) would become a link to another host once made relative.
        assert_eq!(local(&root, "http://localhost:5173//evil.test/x"), None);
        assert_eq!(local(&root, "http://localhost:5173/\\evil.test/x"), None);
        assert_eq!(local(&root, "http://localhost:5173/\t/evil.test/x"), None);
        assert_eq!(local(&root, "http://localhost:5173/a\nb"), None);

        let default_port =
            Upstream::from_config(&cfg("w", "https://app.test", "/", false)).unwrap();
        assert_eq!(
            local(&default_port, "https://app.test:443/a").as_deref(),
            Some("/a")
        );

        let based = Upstream::from_config(&cfg("w", "http://h:1/app/", "/", false)).unwrap();
        assert_eq!(
            local(&based, "http://h:1/app/login").as_deref(),
            Some("/login")
        );
        assert_eq!(local(&based, "http://h:1/app").as_deref(), Some("/"));
        assert_eq!(local(&based, "http://h:1/apple"), None);
        assert_eq!(local(&based, "http://h:1/other"), None);

        let stripped = Upstream::from_config(&cfg("a", "http://h:1/base", "/auth", true)).unwrap();
        assert_eq!(
            local(&stripped, "http://h:1/base/login").as_deref(),
            Some("/auth/login")
        );
        let kept = Upstream::from_config(&cfg("a", "http://h:1", "/auth", false)).unwrap();
        assert_eq!(
            local(&kept, "http://h:1/auth/login").as_deref(),
            Some("/auth/login")
        );
    }

    #[test]
    fn knows_when_it_points_back_at_a_listener() {
        let up = |url: &str| Upstream::from_config(&cfg("f", url, "/", false)).unwrap();
        let at = |a: &str| a.parse::<std::net::SocketAddr>().unwrap();
        assert!(up("http://localhost:8070").is_served_at(at("127.0.0.1:8070")));
        assert!(up("http://127.0.0.1:8070").is_served_at(at("0.0.0.0:8070")));
        assert!(up("http://[::1]:8070").is_served_at(at("[::1]:8070")));
        assert!(up("http://192.168.1.5:8070").is_served_at(at("0.0.0.0:8070")));
        assert!(up("http://localhost").is_served_at(at("127.0.0.1:80")));
        assert!(!up("http://localhost:5173").is_served_at(at("127.0.0.1:8070")));
        assert!(!up("http://192.168.1.5:8070").is_served_at(at("127.0.0.1:8070")));
        assert!(!up("http://example.com:8070").is_served_at(at("127.0.0.1:8070")));
    }

    proptest::proptest! {
        #[test]
        fn target_is_always_a_valid_upstream_uri(path in "/[ -~]{0,40}", strip: bool, prefix in "/[a-z]{0,6}") {
            let Ok(uri) = path.parse::<Uri>() else { return Ok(()) };
            let up = Upstream::from_config(&cfg("p", "https://h:8443/base", &prefix, strip)).unwrap();
            let target = up.target(&uri);
            proptest::prop_assert_eq!(target.scheme_str(), Some("https"));
            proptest::prop_assert_eq!(target.authority().unwrap().as_str(), "h:8443");
            proptest::prop_assert!(target.path().starts_with("/base/"));
            proptest::prop_assert_eq!(target.query(), uri.query());
        }
    }

    #[test]
    fn rejects_bad_urls() {
        let err = |url: &str, prefix: &str| {
            Upstream::from_config(&cfg("x", url, prefix, false)).unwrap_err()
        };
        assert!(matches!(err("ftp://h", "/"), UpstreamError::Url { .. }));
        assert!(matches!(
            err("localhost:3000", "/"),
            UpstreamError::Url { .. }
        ));
        assert!(matches!(
            err("/just/a/path", "/"),
            UpstreamError::Url { .. }
        ));
        assert!(matches!(
            err("http://h/?a=1", "/"),
            UpstreamError::Query { .. }
        ));
        assert!(matches!(
            err("http://h", "api"),
            UpstreamError::Prefix { .. }
        ));
        assert!(matches!(
            err("http://u:pw@h", "/"),
            UpstreamError::Userinfo { .. }
        ));
        assert_eq!(Upstreams::new(&[]).unwrap_err(), UpstreamError::Empty);
        assert!(matches!(
            Upstreams::new(&[
                cfg("a", "http://a", "/api", false),
                cfg("b", "http://b", "/api/", false)
            ]),
            Err(UpstreamError::DuplicatePrefix { .. })
        ));
    }
}
