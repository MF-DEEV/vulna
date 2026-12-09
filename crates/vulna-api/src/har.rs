//! The request log as an HTTP Archive (HAR 1.2), for browser dev tools,
//! Charles, Proxyman and the like.
//!
//! Each request becomes an entry with what the app sent and received. With
//! body capture on, the entry has the headers and bodies too. What Vulna did
//! to the request goes in `_vulna`, which HAR readers ignore, and so does the
//! upstream's own response when a module replaced it.

use axum::http::StatusCode;
use serde::Serialize;
use vulna_core::{
    AppliedModule, BodyOutcome, BodyState, CapturedBody, CapturedExchange, CapturedHeader,
    CapturedMessage, RequestEvent,
};

#[derive(Debug, Serialize)]
pub(crate) struct Har {
    log: Log,
}

#[derive(Debug, Serialize)]
struct Log {
    version: &'static str,
    creator: Creator,
    entries: Vec<Entry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
}

#[derive(Debug, Serialize)]
struct Creator {
    name: &'static str,
    version: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    started_date_time: String,
    time: f64,
    request: Request,
    response: Response,
    cache: Cache,
    timings: Timings,
    #[serde(rename = "_vulna")]
    vulna: Vulna,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    method: String,
    url: String,
    http_version: String,
    cookies: [(); 0],
    headers: Vec<Header>,
    query_string: Vec<Header>,
    #[serde(skip_serializing_if = "Option::is_none")]
    post_data: Option<PostData>,
    headers_size: i64,
    body_size: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PostData {
    mime_type: String,
    text: String,
    #[serde(rename = "_encoding", skip_serializing_if = "Option::is_none")]
    encoding: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    status: u16,
    status_text: String,
    http_version: String,
    cookies: [(); 0],
    headers: Vec<Header>,
    content: Content,
    #[serde(rename = "redirectURL")]
    redirect_url: String,
    headers_size: i64,
    body_size: i64,
    /// Why there is no response, the way Chrome marks failed requests.
    #[serde(rename = "_error", skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Content {
    size: i64,
    mime_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encoding: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
}

#[derive(Debug, Serialize)]
struct Header {
    name: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct Cache {}

#[derive(Debug, Serialize)]
struct Timings {
    send: f64,
    wait: f64,
    receive: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Vulna {
    seq: u64,
    applied: Vec<AppliedModule>,
    upstream: Option<String>,
    upstream_status: Option<u16>,
    upstream_ms: f64,
    injected_ms: f64,
    error: Option<String>,
    body: Option<BodyOutcome>,
    /// The upstream's own response, when a module changed what the app got.
    #[serde(skip_serializing_if = "Option::is_none")]
    upstream_response: Option<UpstreamResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpstreamResponse {
    status: Option<u16>,
    headers: Vec<Header>,
    content: Content,
}

/// One request from the log, with its captured exchange when there is one.
pub(crate) struct Recorded {
    pub(crate) event: RequestEvent,
    pub(crate) exchange: Option<CapturedExchange>,
}

/// Builds the archive. `proxy_url` stands in for the host of requests whose
/// headers were not captured; `left_out` is said in the log's comment.
pub(crate) fn build(recorded: Vec<Recorded>, proxy_url: &str, left_out: &[String]) -> Har {
    let entries = recorded
        .into_iter()
        .map(|r| entry(r.event, r.exchange, proxy_url))
        .collect();
    Har {
        log: Log {
            version: "1.2",
            creator: Creator {
                name: "Vulna",
                version: env!("CARGO_PKG_VERSION"),
            },
            entries,
            comment: (!left_out.is_empty()).then(|| left_out.join(" ")),
        },
    }
}

fn entry(event: RequestEvent, exchange: Option<CapturedExchange>, proxy_url: &str) -> Entry {
    let (request_part, upstream_part, delivered_part) = match exchange {
        Some(x) => (Some(x.request), x.upstream, x.delivered),
        None => (None, None, None),
    };
    let receive = event.body.as_ref().map_or(0.0, |b| b.ms);
    let request = request(&event, request_part, proxy_url);
    let response = response(&event, delivered_part.as_ref());
    let upstream_response = upstream_part
        .filter(|up| replaced(up, delivered_part.as_ref()))
        .map(|up| UpstreamResponse {
            status: up.status,
            content: content(Some(&up)),
            headers: headers(up.headers),
        });
    Entry {
        started_date_time: iso8601(event.started_at_ms),
        time: event.total_ms + receive,
        request,
        response,
        cache: Cache {},
        timings: Timings {
            send: 0.0,
            wait: event.total_ms,
            receive,
        },
        vulna: Vulna {
            seq: event.seq,
            applied: event.applied,
            upstream: event.upstream,
            upstream_status: event.upstream_status,
            upstream_ms: event.upstream_ms,
            injected_ms: event.injected_ms,
            error: event.error,
            body: event.body,
            upstream_response,
        },
    }
}

/// Whether the app got something other than what the upstream sent.
fn replaced(upstream: &CapturedMessage, delivered: Option<&CapturedMessage>) -> bool {
    delivered.is_none_or(|d| {
        d.status != upstream.status
            || d.body.text != upstream.body.text
            || d.body.base64 != upstream.body.base64
    })
}

fn request(event: &RequestEvent, captured: Option<CapturedMessage>, proxy_url: &str) -> Request {
    let host = captured.as_ref().and_then(|m| header(&m.headers, "host"));
    let url = match host {
        Some(host) => format!("http://{host}{}", event.path),
        None => format!("{}{}", proxy_url.trim_end_matches('/'), event.path),
    };
    let query_string = event
        .path
        .split_once('?')
        .map(|(_, query)| query_pairs(query))
        .unwrap_or_default();
    let (headers, post_data, body_size) = match captured {
        Some(m) => {
            let mime_type = header(&m.headers, "content-type").unwrap_or_default();
            let body_size = i64::try_from(m.body.size).unwrap_or(i64::MAX);
            let post_data = (m.body.size > 0).then(|| {
                let (text, encoding) = body_text(&m.body);
                PostData {
                    mime_type,
                    text,
                    encoding,
                }
            });
            (headers(m.headers), post_data, body_size)
        }
        None => (Vec::new(), None, -1),
    };
    Request {
        method: event.method.clone(),
        url,
        http_version: event.version.clone(),
        cookies: [],
        headers,
        query_string,
        post_data,
        headers_size: -1,
        body_size,
    }
}

fn response(event: &RequestEvent, delivered: Option<&CapturedMessage>) -> Response {
    let Some(status) = event.status else {
        return Response {
            status: 0,
            status_text: String::new(),
            http_version: event.version.clone(),
            cookies: [],
            headers: Vec::new(),
            content: Content {
                size: 0,
                mime_type: String::new(),
                text: None,
                encoding: None,
                comment: None,
            },
            redirect_url: String::new(),
            headers_size: -1,
            body_size: -1,
            error: Some(
                event
                    .error
                    .clone()
                    .unwrap_or_else(|| "no response was sent".to_owned()),
            ),
        };
    };
    let headers_list = delivered.map(|m| m.headers.clone()).unwrap_or_default();
    let body_size = match (&event.body, delivered) {
        (_, Some(m)) => i64::try_from(m.body.size).unwrap_or(i64::MAX),
        (Some(b), None) => i64::try_from(b.bytes).unwrap_or(i64::MAX),
        (None, None) => -1,
    };
    let error = event
        .body
        .as_ref()
        .filter(|b| matches!(b.state, BodyState::Failed | BodyState::Abandoned))
        .map(|b| {
            b.error
                .clone()
                .unwrap_or_else(|| "the body did not arrive in full".to_owned())
        });
    Response {
        status,
        status_text: StatusCode::from_u16(status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or_default()
            .to_owned(),
        http_version: event.version.clone(),
        cookies: [],
        redirect_url: header(&headers_list, "location").unwrap_or_default(),
        content: content(delivered),
        headers: headers(headers_list),
        headers_size: -1,
        body_size,
        error,
    }
}

/// A response body as HAR wants it: decoded, as text or base64.
fn content(message: Option<&CapturedMessage>) -> Content {
    let Some(m) = message else {
        return Content {
            size: -1,
            mime_type: String::new(),
            text: None,
            encoding: None,
            comment: Some("body capture was off for this request".to_owned()),
        };
    };
    let (text, encoding) = body_text(&m.body);
    let mut notes: Vec<String> = Vec::new();
    if m.body.partial {
        notes.push(format!(
            "only the first {} bytes were kept (capture max_body_kb)",
            m.body.kept
        ));
    }
    if let Some(note) = &m.body.note {
        notes.push(note.clone());
    }
    Content {
        // The decoded size is known only for a body kept whole.
        size: if m.body.partial || (m.body.encoding.is_some() && !m.body.decoded) {
            i64::try_from(m.body.size).unwrap_or(i64::MAX)
        } else {
            i64::try_from(m.body.kept).unwrap_or(i64::MAX)
        },
        mime_type: header(&m.headers, "content-type").unwrap_or_default(),
        text: Some(text),
        encoding,
        comment: (!notes.is_empty()).then(|| notes.join("; ")),
    }
}

fn body_text(body: &CapturedBody) -> (String, Option<&'static str>) {
    match (&body.text, &body.base64) {
        (Some(text), _) => (text.clone(), None),
        (None, Some(b64)) => (b64.clone(), Some("base64")),
        (None, None) => (String::new(), None),
    }
}

fn headers(list: Vec<CapturedHeader>) -> Vec<Header> {
    list.into_iter()
        .map(|h| Header {
            name: h.name,
            value: h.value,
        })
        .collect()
}

fn header(list: &[CapturedHeader], name: &str) -> Option<String> {
    list.iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.clone())
}

/// `a=1&b=%20x` as pairs, left percent-encoded as HAR readers expect.
fn query_pairs(query: &str) -> Vec<Header> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            Header {
                name: name.to_owned(),
                value: value.to_owned(),
            }
        })
        .collect()
}

/// `2026-12-09T03:13:11.249Z` from Unix milliseconds.
pub(crate) fn iso8601(unix_ms: u64) -> String {
    let (date, time_ms) = (unix_ms / 86_400_000, unix_ms % 86_400_000);
    let (year, month, day) = civil_from_days(date);
    let (h, rest) = (time_ms / 3_600_000, time_ms % 3_600_000);
    let (m, rest) = (rest / 60_000, rest % 60_000);
    let (s, ms) = (rest / 1000, rest % 1000);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}.{ms:03}Z")
}

/// Year, month and day of the `days`-th day after 1970-01-01 (Howard
/// Hinnant's algorithm, for dates from 1970 on).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso8601(1_796_781_191_249), "2026-12-09T01:53:11.249Z");
        assert_eq!(iso8601(4_107_542_399_999), "2100-02-28T23:59:59.999Z");
    }

    #[test]
    fn splits_the_query_string() {
        let pairs = query_pairs("a=1&b=%20x&flag&&c=");
        let pairs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|h| (h.name.as_str(), h.value.as_str()))
            .collect();
        assert_eq!(pairs, [("a", "1"), ("b", "%20x"), ("flag", ""), ("c", "")]);
    }
}
