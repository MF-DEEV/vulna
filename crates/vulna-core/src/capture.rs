//! Opt-in capture of headers and bodies: what the app sent, what the upstream
//! answered and what the app received.
//!
//! An [`Exchange`] is created per request while capture is on, filled by the
//! pipeline as the bodies stream, and handed to the event sink, which decides
//! how long to keep it. Bodies are kept up to a per-body limit; the rest is only
//! counted.

use std::{
    fmt,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use base64::Engine as _;
use http::{HeaderMap, header::CONTENT_ENCODING};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    codec::{self, DecodeEnd},
    event::BodyState,
};

/// Per-body limit when none is configured.
pub const DEFAULT_MAX_BODY_BYTES: usize = 64 * 1024;
/// Upper bound for the per-body limit.
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// A decoded body may be this many times larger than the bytes kept...
const DECODE_FACTOR: usize = 8;
/// ...but no larger than this, or the limit itself if that is larger, so a
/// small compressed body cannot turn into a huge response.
const MAX_DECODED_BYTES: usize = 2 * 1024 * 1024;

/// Whether headers and bodies are captured, and how much of each body is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CaptureSettings {
    pub enabled: bool,
    pub max_body_bytes: u64,
}

/// Bytes kept by all live exchanges created from one engine, so whoever stores
/// them can stay within a memory budget. Only body bytes count: headers are small
/// next to the per-body limit, and decoded copies only live while a snapshot is
/// built.
#[derive(Clone, Debug, Default)]
pub struct CaptureUsage(Arc<AtomicUsize>);

impl PartialEq for CaptureUsage {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl CaptureUsage {
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn add(&self, n: usize) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    fn sub(&self, n: usize) {
        self.0.fetch_sub(n, Ordering::Relaxed);
    }
}

/// One side of an exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// The request as the app sent it.
    Request,
    /// The response as the upstream sent it.
    Upstream,
    /// The response as the app received it.
    Delivered,
}

#[derive(Clone, Debug, Default)]
struct Part {
    status: Option<u16>,
    headers: Vec<CapturedHeader>,
    body: Vec<u8>,
    /// Body bytes that went through, kept or not.
    seen: u64,
    state: BodyState,
    error: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Parts {
    request: Part,
    upstream: Option<Part>,
    delivered: Option<Part>,
}

impl Parts {
    fn get(&mut self, side: Side) -> Option<&mut Part> {
        match side {
            Side::Request => Some(&mut self.request),
            Side::Upstream => self.upstream.as_mut(),
            Side::Delivered => self.delivered.as_mut(),
        }
    }

    fn kept(&self) -> usize {
        [
            Some(&self.request),
            self.upstream.as_ref(),
            self.delivered.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|p| p.body.len())
        .sum()
    }
}

/// Headers and bodies of one request, filled while it runs.
pub struct Exchange {
    limit: usize,
    usage: CaptureUsage,
    parts: Mutex<Parts>,
}

impl fmt::Debug for Exchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exchange")
            .field("limit", &self.limit)
            .field("kept", &self.lock().kept())
            .finish_non_exhaustive()
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        let kept = self.lock().kept();
        self.usage.sub(kept);
    }
}

fn headers_of(map: &HeaderMap) -> Vec<CapturedHeader> {
    map.iter()
        .map(|(name, value)| CapturedHeader {
            name: name.as_str().to_owned(),
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
        .collect()
}

impl Exchange {
    pub(crate) fn new(limit: usize, usage: CaptureUsage, request_headers: &HeaderMap) -> Self {
        Self {
            limit,
            usage,
            parts: Mutex::new(Parts {
                request: Part {
                    headers: headers_of(request_headers),
                    ..Part::default()
                },
                upstream: None,
                delivered: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Parts> {
        self.parts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Bytes kept per body.
    #[must_use]
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Bytes kept by every exchange that shares this one's usage counter.
    #[must_use]
    pub fn usage(&self) -> usize {
        self.usage.bytes()
    }

    pub(crate) fn respond(&self, side: Side, status: u16, headers: &HeaderMap) {
        let part = Part {
            status: Some(status),
            headers: headers_of(headers),
            ..Part::default()
        };
        let mut parts = self.lock();
        let slot = match side {
            Side::Request => return,
            Side::Upstream => &mut parts.upstream,
            Side::Delivered => &mut parts.delivered,
        };
        let dropped = slot.replace(part).map_or(0, |old| old.body.len());
        drop(parts);
        self.usage.sub(dropped);
    }

    pub(crate) fn append(&self, side: Side, chunk: &[u8]) {
        let mut parts = self.lock();
        let Some(part) = parts.get(side) else { return };
        part.seen += chunk.len() as u64;
        let keep = self.limit.saturating_sub(part.body.len()).min(chunk.len());
        part.body.extend_from_slice(&chunk[..keep]);
        drop(parts);
        self.usage.add(keep);
    }

    pub(crate) fn end(&self, side: Side, state: BodyState, error: Option<String>) {
        if let Some(part) = self.lock().get(side) {
            part.state = state;
            part.error = error;
        }
    }

    /// What has been captured so far, with bodies decoded for display.
    #[must_use]
    pub fn snapshot(&self) -> CapturedExchange {
        let parts = self.lock().clone();
        let render = |part: &Part| render(part, self.limit);
        CapturedExchange {
            limit: self.limit as u64,
            request: render(&parts.request),
            upstream: parts.upstream.as_ref().map(render),
            delivered: parts.delivered.as_ref().map(render),
        }
    }
}

fn render(part: &Part, limit: usize) -> CapturedMessage {
    let encodings: Vec<&str> = part
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case(CONTENT_ENCODING.as_str()))
        .map(|h| h.value.as_str())
        .collect();
    let encoding = (!encodings.is_empty()).then(|| encodings.join(", "));
    let cut = part.seen > part.body.len() as u64;
    let mut note = None;
    let mut decoded = false;
    let decode_limit = limit
        .saturating_mul(DECODE_FACTOR)
        .min(MAX_DECODED_BYTES.max(limit));
    let codings = encoding
        .as_deref()
        // An empty body (HEAD, 204, 304) has nothing to decode.
        .filter(|_| part.seen > 0)
        .map(|value| (value, codec::codings(value)));
    let (bytes, partial) = match codings {
        None => (part.body.clone(), cut),
        Some((_, Some(codings))) if codings.is_empty() => (part.body.clone(), cut),
        Some((_, Some(codings))) => {
            let out = codec::decode(&codings, &part.body, decode_limit);
            decoded = true;
            note = match out.end {
                DecodeEnd::Complete => None,
                DecodeEnd::Limit => Some("the decoded body is shortened for display".to_owned()),
                // A body that was cut short naturally stops decoding at the cut.
                DecodeEnd::Broken if cut || part.state != BodyState::Complete => None,
                DecodeEnd::Broken => Some("the body does not decode cleanly".to_owned()),
            };
            (out.bytes, cut || out.end != DecodeEnd::Complete)
        }
        Some((value, None)) => {
            note = Some(format!("`{value}` is not decoded"));
            (part.body.clone(), cut)
        }
    };
    // Bytes still arriving, or cut off, may end inside a character too.
    let open_end = partial || part.state != BodyState::Complete;
    let (text, base64) = match as_text(&bytes, open_end) {
        Some(text) => (Some(text.to_owned()), None),
        None => (
            None,
            Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
        ),
    };
    CapturedMessage {
        status: part.status,
        headers: part.headers.clone(),
        body: CapturedBody {
            size: part.seen,
            kept: part.body.len() as u64,
            state: part.state,
            error: part.error.clone(),
            encoding,
            decoded,
            text,
            base64,
            partial,
            note,
        },
    }
}

/// The bytes as text if they are UTF-8 and mostly printable: JSON spells every
/// control character as `\u00XX`, six times its size. A body with an
/// `open_end` may stop in the middle of a character, which is dropped.
fn as_text(bytes: &[u8], open_end: bool) -> Option<&str> {
    let controls = bytes
        .iter()
        .filter(|&&b| (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r')) || b == 0x7f)
        .count();
    if controls * 100 > bytes.len() {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(e) if open_end && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CapturedHeader {
    pub name: String,
    pub value: String,
}

/// Captured headers and bodies of one request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CapturedExchange {
    /// Bytes kept per body.
    pub limit: u64,
    /// The request as the app sent it.
    pub request: CapturedMessage,
    /// The response as the upstream sent it; empty when it was not reached.
    pub upstream: Option<CapturedMessage>,
    /// The response as the app received it; empty when none was sent.
    pub delivered: Option<CapturedMessage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CapturedMessage {
    /// Response status; empty for the request.
    pub status: Option<u16>,
    pub headers: Vec<CapturedHeader>,
    pub body: CapturedBody,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CapturedBody {
    /// Bytes that went through, as sent (still encoded).
    pub size: u64,
    /// Bytes kept, at most the capture limit.
    pub kept: u64,
    pub state: BodyState,
    pub error: Option<String>,
    /// `content-encoding` as sent.
    pub encoding: Option<String>,
    /// `encoding` was undone for `text` or `base64`.
    pub decoded: bool,
    /// The kept bytes (decoded) when they are UTF-8.
    pub text: Option<String>,
    /// The kept bytes (decoded) otherwise.
    pub base64: Option<String>,
    /// `text` or `base64` holds only the start of the body.
    pub partial: bool,
    /// Why the body could not be shown in full, e.g. an unknown encoding.
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use http::HeaderValue;

    use super::*;

    fn exchange(limit: usize, usage: &CaptureUsage) -> Exchange {
        let mut headers = HeaderMap::new();
        headers.insert("x-app", HeaderValue::from_static("1"));
        Exchange::new(limit, usage.clone(), &headers)
    }

    #[test]
    fn keeps_bodies_up_to_the_limit_and_counts_the_rest() {
        let usage = CaptureUsage::default();
        let ex = exchange(8, &usage);
        ex.append(Side::Request, b"hello ");
        ex.append(Side::Request, b"world");
        ex.end(Side::Request, BodyState::Complete, None);
        ex.respond(Side::Upstream, 200, &HeaderMap::new());
        ex.append(Side::Upstream, b"ok");
        assert_eq!(usage.bytes(), 10);

        let snap = ex.snapshot();
        assert_eq!(snap.request.headers[0].name, "x-app");
        assert_eq!(snap.request.body.text.as_deref(), Some("hello wo"));
        assert_eq!(snap.request.body.size, 11);
        assert_eq!(snap.request.body.kept, 8);
        assert!(snap.request.body.partial);
        assert_eq!(snap.upstream.as_ref().unwrap().status, Some(200));
        assert_eq!(snap.upstream.unwrap().body.state, BodyState::Streaming);
        assert!(snap.delivered.is_none());

        drop(ex);
        assert_eq!(usage.bytes(), 0);
    }

    #[test]
    fn decodes_compressed_bodies() {
        let usage = CaptureUsage::default();
        let ex = exchange(1024, &usage);
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        ex.respond(Side::Delivered, 200, &headers);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(br#"{"a":1}"#).unwrap();
        let encoded = gz.finish().unwrap();
        ex.append(Side::Delivered, &encoded);
        ex.end(Side::Delivered, BodyState::Complete, None);

        let body = ex.snapshot().delivered.unwrap().body;
        assert_eq!(body.text.as_deref(), Some(r#"{"a":1}"#));
        assert!(body.decoded);
        assert!(!body.partial);
        assert_eq!(body.size, encoded.len() as u64);
        assert_eq!(body.encoding.as_deref(), Some("gzip"));
    }

    #[test]
    fn unknown_encodings_and_binary_bodies_come_back_as_base64() {
        let usage = CaptureUsage::default();
        let ex = exchange(1024, &usage);
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("zstd"));
        ex.respond(Side::Upstream, 200, &headers);
        ex.append(Side::Upstream, &[0xff, 0x00, 0xfe]);
        let body = ex.snapshot().upstream.unwrap().body;
        assert_eq!(body.text, None);
        assert_eq!(body.base64.as_deref(), Some("/wD+"));
        assert!(!body.decoded);
        assert!(body.note.unwrap().contains("zstd"));
    }

    #[test]
    fn a_prefix_cut_inside_a_character_is_still_text() {
        let usage = CaptureUsage::default();
        let ex = exchange(4, &usage);
        ex.append(Side::Request, "abcé".as_bytes());
        let body = ex.snapshot().request.body;
        assert_eq!(body.text.as_deref(), Some("abc"));
        assert!(body.partial);
    }

    #[test]
    fn a_streaming_body_cut_inside_a_character_is_still_text() {
        let usage = CaptureUsage::default();
        let ex = exchange(1024, &usage);
        ex.respond(Side::Upstream, 200, &HeaderMap::new());
        ex.append(Side::Upstream, &"data: zażółć\n".as_bytes()[..9]);
        let body = ex.snapshot().upstream.unwrap().body;
        assert_eq!(body.text.as_deref(), Some("data: za"));
        ex.end(Side::Upstream, BodyState::Failed, Some("eof".into()));
        let body = ex.snapshot().upstream.unwrap().body;
        assert_eq!(body.text.as_deref(), Some("data: za"));
        ex.end(Side::Upstream, BodyState::Complete, None);
        assert_eq!(ex.snapshot().upstream.unwrap().body.text, None);
    }

    #[test]
    fn an_empty_encoded_body_is_not_broken() {
        let usage = CaptureUsage::default();
        let ex = exchange(1024, &usage);
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        ex.respond(Side::Upstream, 304, &headers);
        ex.end(Side::Upstream, BodyState::Complete, None);
        let body = ex.snapshot().upstream.unwrap().body;
        assert_eq!(body.note, None);
        assert!(!body.partial);
        assert_eq!(body.text.as_deref(), Some(""));
    }

    #[test]
    fn content_encoding_over_two_header_lines() {
        let usage = CaptureUsage::default();
        let ex = exchange(1024, &usage);
        let mut headers = HeaderMap::new();
        headers.append(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        headers.append(CONTENT_ENCODING, HeaderValue::from_static("br"));
        ex.respond(Side::Upstream, 200, &headers);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"hello").unwrap();
        let gz = gz.finish().unwrap();
        let mut br = Vec::new();
        {
            let mut w = brotli::CompressorWriter::new(&mut br, 4096, 5, 22);
            w.write_all(&gz).unwrap();
        }
        ex.append(Side::Upstream, &br);
        ex.end(Side::Upstream, BodyState::Complete, None);
        let body = ex.snapshot().upstream.unwrap().body;
        assert_eq!(body.text.as_deref(), Some("hello"));
        assert_eq!(body.encoding.as_deref(), Some("gzip, br"));
    }

    #[test]
    fn a_compression_bomb_stays_small_on_the_wire() {
        let usage = CaptureUsage::default();
        let ex = exchange(MAX_BODY_BYTES, &usage);
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        ex.respond(Side::Upstream, 200, &headers);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(&vec![0u8; 100 << 20]).unwrap();
        let gz = gz.finish().unwrap();
        ex.append(Side::Upstream, &gz);
        ex.end(Side::Upstream, BodyState::Complete, None);
        let json = serde_json::to_string(&ex.snapshot()).unwrap();
        assert!(json.len() < 16 << 20, "{} B of JSON", json.len());

        let ones = exchange(MAX_BODY_BYTES, &usage);
        ones.respond(Side::Upstream, 200, &headers);
        let mut ones_gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        ones_gz.write_all(&vec![1u8; 100 << 20]).unwrap();
        ones.append(Side::Upstream, &ones_gz.finish().unwrap());
        ones.end(Side::Upstream, BodyState::Complete, None);
        let json = serde_json::to_string(&ones.snapshot()).unwrap();
        assert!(json.len() < 16 << 20, "{} B of JSON", json.len());

        let small = exchange(64 * 1024, &usage);
        small.respond(Side::Upstream, 200, &headers);
        small.append(Side::Upstream, &gz);
        let body = small.snapshot().upstream.unwrap().body;
        assert!(body.partial);
        assert_eq!(body.text, None, "NUL bytes are shown as binary");
        assert_eq!(as_text(b"a\tb\r\nc", false), Some("a\tb\r\nc"));
        assert_eq!(
            as_text(b"\x1b[1mbold\x1b[0m and a long tail of plain text", false),
            None
        );
    }

    #[test]
    fn replacing_a_response_releases_its_bytes() {
        let usage = CaptureUsage::default();
        let ex = exchange(64, &usage);
        ex.respond(Side::Delivered, 200, &HeaderMap::new());
        ex.append(Side::Delivered, b"0123456789");
        ex.respond(Side::Delivered, 500, &HeaderMap::new());
        assert_eq!(usage.bytes(), 0);
    }
}
