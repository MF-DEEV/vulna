//! The request log as an HTTP Archive (HAR 1.2), for browser dev tools,
//! Charles, Proxyman and the like.
//!
//! Each request becomes an entry with what the app sent and received. With
//! body capture on, the entry has the headers and bodies too. What Vulna did
//! to the request goes in `_vulna`, which HAR readers ignore, and so does the
//! upstream's own response when a module replaced it.

use std::{
    convert::Infallible,
    pin::Pin,
    task::{Context, Poll},
};

use axum::{
    body::{Bytes, HttpBody},
    http::StatusCode,
};
use http_body::Frame;
use serde::Serialize;
use vulna_core::{
    AppliedModule, BodyOutcome, BodyState, CapturedBody, CapturedExchange, CapturedHeader,
    CapturedMessage, RequestEvent,
};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<i64>,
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

/// The response body of an export: the pieces [`write`] sends, in order.
pub(crate) struct Stream(tokio::sync::mpsc::Receiver<Bytes>);

impl Stream {
    pub(crate) fn new(pieces: tokio::sync::mpsc::Receiver<Bytes>) -> Self {
        Self(pieces)
    }
}

impl HttpBody for Stream {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|piece| piece.map(|b| Ok(Frame::data(b))))
    }
}

/// Writes the archive a piece at a time through `emit`, building one entry
/// (and decoding one request's bodies) at a time, so a large log never sits
/// in memory whole. `proxy_url` stands in for the host of requests whose
/// headers were not captured; `left_out` goes in the log's comment. Stops
/// early when `emit` returns `false`.
pub(crate) fn write(
    recorded: impl IntoIterator<Item = Recorded>,
    proxy_url: &str,
    connections: usize,
    mut emit: impl FnMut(Vec<u8>) -> bool,
) -> serde_json::Result<()> {
    let creator = serde_json::to_string(&Creator {
        name: "Vulna",
        version: env!("CARGO_PKG_VERSION"),
    })?;
    let head = format!(r#"{{"log":{{"version":"1.2","creator":{creator},"entries":["#);
    if !emit(head.into_bytes()) {
        return Ok(());
    }
    let mut evicted = 0;
    for (i, r) in recorded.into_iter().enumerate() {
        evicted += usize::from(r.event.captured && r.exchange.is_none());
        let mut piece = if i == 0 { Vec::new() } else { vec![b','] };
        serde_json::to_writer(&mut piece, &entry(r.event, r.exchange, proxy_url))?;
        if !emit(piece) {
            return Ok(());
        }
    }
    // Last, so it can count the bodies let go while the file was written.
    let mut notes = Vec::new();
    if connections > 0 {
        notes.push(format!(
            "{connections} connection(s) an Offline rule reset as a whole are not requests and are left out."
        ));
    }
    if evicted > 0 {
        notes.push(format!(
            "{evicted} request(s) lost their captured bodies to the {} MiB capture budget.",
            crate::CAPTURE_BUDGET_BYTES / (1024 * 1024)
        ));
    }
    let tail = if notes.is_empty() {
        "]}}".to_owned()
    } else {
        format!(
            r#"],"comment":{}}}}}"#,
            serde_json::to_string(&notes.join(" "))?
        )
    };
    emit(tail.into_bytes());
    Ok(())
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
            content: content(Some(&up), true),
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
                    comment: body_comment(&m.body),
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
                compression: None,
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
        content: content(delivered, event.captured),
        headers: headers(headers_list),
        headers_size: -1,
        body_size,
        error,
    }
}

/// A response body as HAR wants it: decoded, as text or base64. `captured`
/// says whether the request ran with capture on.
fn content(message: Option<&CapturedMessage>, captured: bool) -> Content {
    let Some(m) = message else {
        return Content {
            size: -1,
            compression: None,
            mime_type: String::new(),
            text: None,
            encoding: None,
            comment: Some(missing_bodies(captured).to_owned()),
        };
    };
    let (text, encoding) = body_text(&m.body);
    let shown = decoded_len(&text, encoding);
    // Whole and readable: the decoded length. Cut short without an encoding:
    // the bytes that went through. Otherwise only what is shown is known.
    let size = if !m.body.partial && (m.body.encoding.is_none() || m.body.decoded) {
        shown
    } else if m.body.partial && !m.body.decoded {
        m.body.size
    } else {
        shown
    };
    let compression = (m.body.decoded && !m.body.partial && size > m.body.size)
        .then(|| i64::try_from(size - m.body.size).unwrap_or(i64::MAX));
    Content {
        size: i64::try_from(size).unwrap_or(i64::MAX),
        compression,
        mime_type: header(&m.headers, "content-type").unwrap_or_default(),
        text: Some(text),
        encoding,
        comment: body_comment(&m.body),
    }
}

/// Why an entry has no headers or bodies.
fn missing_bodies(captured: bool) -> &'static str {
    if captured {
        "the captured bodies were let go to keep captures within the capture budget"
    } else {
        "body capture was off for this request"
    }
}

/// What a reader should know about a captured body: it was cut at the
/// capture limit, was still arriving, or could not be decoded.
fn body_comment(body: &CapturedBody) -> Option<String> {
    let mut notes: Vec<String> = Vec::new();
    if body.partial && body.kept < body.size {
        notes.push(format!(
            "only the first {} bytes were kept (capture max_body_kb)",
            body.kept
        ));
    }
    if body.state == BodyState::Streaming {
        notes.push("the body was still arriving when the file was exported".to_owned());
    }
    if let Some(note) = &body.note {
        notes.push(note.clone());
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// Bytes in `text`, decoding base64 when `encoding` says so.
fn decoded_len(text: &str, encoding: Option<&str>) -> u64 {
    let len = if encoding == Some("base64") {
        let padding = text.bytes().rev().take_while(|&b| b == b'=').count();
        (text.len() / 4 * 3).saturating_sub(padding)
    } else {
        text.len()
    };
    u64::try_from(len).unwrap_or(u64::MAX)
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

    fn event(status: Option<u16>) -> RequestEvent {
        RequestEvent {
            id: 1,
            seq: 1,
            started_at_ms: 0,
            method: "GET".into(),
            version: "HTTP/2".into(),
            path: "/img".into(),
            connection: None,
            upstream: Some("api".into()),
            upstream_status: status,
            status,
            upstream_ms: 3.0,
            injected_ms: 0.0,
            total_ms: 4.0,
            applied: Vec::new(),
            error: None,
            upgrade: false,
            body: None,
            captured: true,
            mutation: None,
        }
    }

    fn message(status: Option<u16>, body: CapturedBody) -> CapturedMessage {
        CapturedMessage {
            status,
            headers: vec![CapturedHeader {
                name: "content-type".into(),
                value: "image/png".into(),
            }],
            body,
        }
    }

    fn body(text: Option<&str>, base64: Option<&str>, size: u64, kept: u64) -> CapturedBody {
        CapturedBody {
            size,
            kept,
            state: BodyState::Complete,
            error: None,
            encoding: None,
            decoded: false,
            text: text.map(str::to_owned),
            base64: base64.map(str::to_owned),
            partial: kept < size,
            note: None,
        }
    }

    /// Writes `recorded` and parses the result back.
    fn archive(recorded: Vec<Recorded>, connections: usize) -> serde_json::Value {
        let mut out = Vec::new();
        write(recorded, "http://localhost:8080", connections, |piece| {
            out.extend_from_slice(&piece);
            true
        })
        .unwrap();
        serde_json::from_slice(&out).unwrap()
    }

    #[test]
    fn writes_a_whole_archive_a_piece_at_a_time() {
        let empty = archive(Vec::new(), 0);
        assert_eq!(empty["log"]["version"], "1.2");
        assert_eq!(empty["log"]["entries"], serde_json::json!([]));
        assert!(empty["log"].get("comment").is_none());

        let two = archive(
            vec![
                Recorded {
                    event: event(Some(200)),
                    exchange: None,
                },
                Recorded {
                    event: event(Some(201)),
                    exchange: None,
                },
            ],
            2,
        );
        assert_eq!(two["log"]["entries"].as_array().unwrap().len(), 2);
        assert_eq!(
            two["log"]["comment"],
            "2 connection(s) an Offline rule reset as a whole are not requests and are left out. \
             2 request(s) lost their captured bodies to the 64 MiB capture budget."
        );

        // A reader that hangs up stops the writing.
        let mut pieces = 0;
        write(
            vec![Recorded {
                event: event(Some(200)),
                exchange: None,
            }],
            "",
            0,
            |_| {
                pieces += 1;
                false
            },
        )
        .unwrap();
        assert_eq!(pieces, 1);
    }

    #[test]
    fn a_request_without_a_response_has_status_zero_and_the_reason() {
        let mut lost = event(None);
        lost.error = Some("an Offline rule reset the connection".into());
        lost.captured = false;
        let har = archive(
            vec![Recorded {
                event: lost,
                exchange: None,
            }],
            0,
        );
        let entry = &har["log"]["entries"][0];
        assert_eq!(entry["response"]["status"], 0);
        assert_eq!(
            entry["response"]["_error"],
            "an Offline rule reset the connection"
        );
        assert_eq!(entry["request"]["url"], "http://localhost:8080/img");
        assert_eq!(entry["request"]["httpVersion"], "HTTP/2");
    }

    #[test]
    fn says_why_bodies_are_missing() {
        let mut kept = event(Some(200));
        kept.captured = false;
        let har = archive(
            vec![
                Recorded {
                    event: kept,
                    exchange: None,
                },
                Recorded {
                    event: event(Some(200)),
                    exchange: None,
                },
            ],
            0,
        );
        let comment = |i: usize| har["log"]["entries"][i]["response"]["content"]["comment"].clone();
        assert_eq!(comment(0), "body capture was off for this request");
        assert!(comment(1).as_str().unwrap().contains("capture budget"));
    }

    #[test]
    fn binary_and_truncated_bodies_say_so() {
        let mut upload = body(None, Some("AAAA"), 10, 3);
        upload.state = BodyState::Complete;
        let mut arriving = body(None, Some("iVBORw=="), 9, 4);
        arriving.state = BodyState::Streaming;
        let exchange = CapturedExchange {
            limit: 4,
            request: CapturedMessage {
                status: None,
                headers: vec![CapturedHeader {
                    name: "host".into(),
                    value: "app.test:8080".into(),
                }],
                body: upload,
            },
            upstream: Some(message(Some(200), arriving.clone())),
            delivered: Some(message(Some(200), arriving)),
        };
        let har = archive(
            vec![Recorded {
                event: event(Some(200)),
                exchange: Some(exchange),
            }],
            0,
        );
        let entry = &har["log"]["entries"][0];
        assert_eq!(entry["request"]["url"], "http://app.test:8080/img");
        assert_eq!(entry["request"]["postData"]["_encoding"], "base64");
        assert!(
            entry["request"]["postData"]["comment"]
                .as_str()
                .unwrap()
                .contains("first 3 bytes")
        );
        let content = &entry["response"]["content"];
        assert_eq!(content["encoding"], "base64");
        assert_eq!(content["text"], "iVBORw==");
        assert_eq!(content["size"], 9);
        let comment = content["comment"].as_str().unwrap();
        assert!(comment.contains("first 4 bytes"), "{comment}");
        assert!(comment.contains("still arriving"), "{comment}");
        assert_eq!(entry["response"]["bodySize"], 9);
        // Nothing was replaced, so the upstream's response is not repeated.
        assert!(entry["_vulna"].get("upstreamResponse").is_none());
    }

    #[test]
    fn a_cut_body_left_encoded_reports_the_size_that_went_through() {
        let mut zstd = body(None, Some("AAAA"), 200_000, 3);
        zstd.encoding = Some("zstd".into());
        let content = content(Some(&message(Some(200), zstd)), true);
        assert_eq!(content.size, 200_000);
        assert_eq!(content.compression, None);

        // Shortened only for display: nothing was cut at the capture limit.
        let mut short = body(Some("{}"), None, 19, 19);
        short.partial = true;
        short.note = Some("the decoded body is shortened for display".into());
        assert_eq!(
            body_comment(&short).as_deref(),
            Some("the decoded body is shortened for display")
        );
    }

    #[test]
    fn a_decoded_body_reports_its_size_and_compression() {
        let mut gz = body(Some("hello hello hello"), None, 9, 9);
        gz.encoding = Some("gzip".into());
        gz.decoded = true;
        let content = content(Some(&message(Some(200), gz)), true);
        assert_eq!(content.size, 17);
        assert_eq!(content.compression, Some(8));
        assert_eq!(decoded_len("iVBORw==", Some("base64")), 4);
        assert_eq!(decoded_len("AAAA", Some("base64")), 3);
        assert_eq!(decoded_len("héllo", None), 6);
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
