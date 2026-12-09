//! JSON corruption for the Mutate module: values turned to `null`, wrong types,
//! missing keys, emptied arrays, very long strings and odd characters.
//!
//! The document is parsed into a [`Json`] tree that keeps key order, duplicate
//! keys and the exact text of numbers, changed in place and written back as
//! compact JSON. The output is always valid JSON, and nothing changes that the
//! report does not list.

use rand::{Rng, RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::json::Json;

/// Length of a string made long by [`Mutation::LongString`], in characters.
pub const LONG_STRING_CHARS: usize = 10_000;
/// At most this many values are changed in one response.
pub const MAX_CHANGES: usize = 500;
/// Long strings stop being made once a body has grown by this much.
pub const MAX_GROWTH_BYTES: usize = 2 * 1024 * 1024;
/// Larger bodies pass through untouched.
pub const MAX_MUTATE_BYTES: usize = 4 * 1024 * 1024;
/// Changes listed in a [`MutationReport`]; the rest are only counted.
pub const MAX_LISTED_CHANGES: usize = 50;

/// One kind of corruption.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Mutation {
    /// A value becomes `null`.
    Null,
    /// A value changes type: `42` becomes `"42"`, a string a number, an object
    /// an array of its values, and so on.
    WrongType,
    /// A key disappears from its object.
    MissingKey,
    /// A non-empty array becomes `[]`.
    EmptyArray,
    /// A string becomes very long.
    LongString,
    /// A string gets emoji, right-to-left marks, zero-width spaces, combining
    /// characters or markup mixed in.
    OddChars,
}

impl Mutation {
    pub const ALL: [Self; 6] = [
        Self::Null,
        Self::WrongType,
        Self::MissingKey,
        Self::EmptyArray,
        Self::LongString,
        Self::OddChars,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::WrongType => "wrong_type",
            Self::MissingKey => "missing_key",
            Self::EmptyArray => "empty_array",
            Self::LongString => "long_string",
            Self::OddChars => "odd_chars",
        }
    }

    fn applies_to(self, value: &Json<'_>, in_object: bool) -> bool {
        match self {
            Self::Null => !value.is_null(),
            Self::WrongType => true,
            // `Slot::Member` with no earlier duplicate; see `applicable`.
            Self::MissingKey => in_object,
            Self::EmptyArray => matches!(value, Json::Array(items) if !items.is_empty()),
            Self::LongString | Self::OddChars => matches!(value, Json::String(_)),
        }
    }
}

/// One changed value, addressed by a JSON pointer (RFC 6901).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MutationChange {
    pub pointer: String,
    pub kind: Mutation,
}

/// What the Mutate module did to a response.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MutationReport {
    /// The first [`MAX_LISTED_CHANGES`] changes, in document order.
    pub changes: Vec<MutationChange>,
    /// All changes made.
    pub total: u32,
    /// Why the response was left alone, e.g. it was not JSON.
    pub skipped: Option<String>,
}

impl MutationReport {
    #[must_use]
    pub fn skipped(reason: impl Into<String>) -> Self {
        Self {
            skipped: Some(reason.into()),
            ..Self::default()
        }
    }
}

const ODD: &[&str] = &[
    "🦀🔥💥",
    "\u{202E}txet desrever",
    "zero\u{200B}width\u{200B}space",
    "Z\u{0336}a\u{0337}l\u{0338}g\u{0335}o\u{0334}",
    "\"quotes' & <script>alert(1)</script>",
    "\u{0000}",
    "𝕦𝕟𝕚𝕔𝕠𝕕𝕖 ﷽",
    "  padded  ",
    "line\nbreak\ttab",
    "👩🏽‍💻👨‍👩‍👧",
];

/// Mutations that apply to a value, out of the enabled ones, always in
/// [`Mutation::ALL`] order so a seed picks the same way however they are listed.
///
/// `removable` is false for array items, and for an object member with an
/// earlier member of the same key, which removing it would uncover.
fn applicable(enabled: &[Mutation], value: &Json<'_>, removable: bool) -> ([Mutation; 6], usize) {
    let mut kinds = [Mutation::Null; 6];
    let mut n = 0;
    for kind in Mutation::ALL {
        if enabled.contains(&kind) && kind.applies_to(value, removable) {
            kinds[n] = kind;
            n += 1;
        }
    }
    (kinds, n)
}

fn children(value: &Json<'_>) -> (usize, bool) {
    match value {
        Json::Object(members) => (members.len(), true),
        Json::Array(items) => (items.len(), false),
        _ => (0, false),
    }
}

fn child_mut<'d, 'a>(value: &'d mut Json<'a>, i: usize) -> Option<&'d mut Json<'a>> {
    match value {
        Json::Object(members) => members.get_mut(i).map(|(_, v)| v),
        Json::Array(items) => items.get_mut(i),
        _ => None,
    }
}

/// For each member: whether a later member has the same key (parsers keep the
/// last one, so a change to this one would not be seen), and whether an
/// earlier one does (removing this one would uncover it).
fn duplicates(members: &[(std::borrow::Cow<'_, str>, Json<'_>)]) -> Vec<(bool, bool)> {
    let mut out = vec![(false, false); members.len()];
    let mut seen = std::collections::HashSet::new();
    for (i, (key, _)) in members.iter().enumerate().rev() {
        out[i].0 = !seen.insert(key.as_ref());
    }
    seen.clear();
    for (i, (key, _)) in members.iter().enumerate() {
        out[i].1 = !seen.insert(key.as_ref());
    }
    out
}

/// Values below `value` that at least one enabled mutation applies to.
fn count(value: &Json<'_>, enabled: &[Mutation]) -> usize {
    let visit = |child: &Json<'_>, in_object: bool| {
        usize::from(applicable(enabled, child, in_object).1 > 0) + count(child, enabled)
    };
    match value {
        Json::Object(members) => members
            .iter()
            .zip(duplicates(members))
            .filter(|(_, (hidden, _))| !hidden)
            .map(|((_, v), (_, uncovers))| visit(v, !uncovers))
            .sum(),
        Json::Array(items) => items.iter().map(|v| visit(v, false)).sum(),
        _ => 0,
    }
}

/// The changes made by [`mutate_value`]: the first [`MAX_LISTED_CHANGES`]
/// with their pointers, and how many there were in all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub listed: Vec<MutationChange>,
    pub total: usize,
}

/// Walks the document in the order candidates were counted and changes the
/// ones whose number was picked.
struct Walk<'p, R: ?Sized> {
    enabled: &'p [Mutation],
    picks: &'p [usize],
    next_pick: usize,
    counter: usize,
    path: Vec<usize>,
    made: Vec<(Vec<usize>, Mutation)>,
    /// Bytes the written document has grown by so far.
    grown: usize,
    rng: &'p mut R,
}

/// The most a mutation can add to the written document, in bytes.
fn growth(kind: Mutation, value: &Json<'_>) -> usize {
    const ODD_MAX: usize = 64;
    match (kind, value) {
        (Mutation::LongString, Json::String(s)) => {
            let target = LONG_STRING_CHARS.max(s.chars().count() + 1);
            // Every character repeated may need escaping, at worst `\u00XX`.
            target * 6 - written_len(s).min(target * 6)
        }
        (Mutation::OddChars, _) => ODD_MAX,
        // `[a, b]` becomes `{"0": a, "1": b}`.
        (Mutation::WrongType, Json::Array(items)) => {
            items.len() * (items.len().to_string().len() + 3)
        }
        (Mutation::WrongType, Json::Bool(_) | Json::Number(_)) => 2,
        (Mutation::WrongType, Json::String(s)) => s.chars().count().to_string().len(),
        _ => 0,
    }
}

/// Length of a string once written as JSON.
fn written_len(s: &str) -> usize {
    s.len()
        + s.bytes()
            .map(|b| match b {
                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 1,
                0..0x20 => 5,
                _ => 0,
            })
            .sum::<usize>()
}

impl<R: Rng + ?Sized> Walk<'_, R> {
    fn walk(&mut self, node: &mut Json<'_>) {
        let (len, in_object) = children(node);
        let dups = match node {
            Json::Object(members) => duplicates(members),
            _ => Vec::new(),
        };
        for i in 0..len {
            if self.next_pick >= self.picks.len() {
                return;
            }
            let (hidden, uncovers) = dups.get(i).copied().unwrap_or_default();
            if hidden {
                continue;
            }
            let Some(child) = child_mut(node, i) else {
                return;
            };
            self.path.push(i);
            let (kinds, n) = applicable(self.enabled, child, in_object && !uncovers);
            if n > 0 {
                let number = self.counter;
                self.counter += 1;
                if self.picks[self.next_pick] == number {
                    self.next_pick += 1;
                    // Whatever was inside is replaced, so its candidates go too.
                    self.counter += count(child, self.enabled);
                    while self
                        .picks
                        .get(self.next_pick)
                        .is_some_and(|&p| p < self.counter)
                    {
                        self.next_pick += 1;
                    }
                    // Changes that would grow the body past the budget are left out.
                    let room = MAX_GROWTH_BYTES.saturating_sub(self.grown);
                    let mut kept = [Mutation::Null; 6];
                    let mut m = 0;
                    for &k in &kinds[..n] {
                        if growth(k, child) <= room {
                            kept[m] = k;
                            m += 1;
                        }
                    }
                    if m > 0 {
                        let kind = kept[self.rng.random_range(0..m)];
                        self.grown += growth(kind, child);
                        *child = mutated(child, kind, self.rng);
                        self.made.push((self.path.clone(), kind));
                    }
                    self.path.pop();
                    continue;
                }
            }
            self.walk(child);
            self.path.pop();
        }
    }
}

fn mutated<'a, R: Rng + ?Sized>(value: &Json<'a>, kind: Mutation, rng: &mut R) -> Json<'a> {
    match kind {
        Mutation::Null => Json::Null,
        // Removed members are skipped when the document is written.
        Mutation::MissingKey => Json::Removed,
        Mutation::WrongType => wrong_type(value),
        Mutation::EmptyArray => Json::Array(Vec::new()),
        Mutation::LongString => {
            Json::String(long_string(value.as_str().unwrap_or_default()).into())
        }
        Mutation::OddChars => {
            Json::String(odd_chars(value.as_str().unwrap_or_default(), rng).into())
        }
    }
}

/// Keys longer than this are shortened in pointers, so a report stays small.
const MAX_POINTER_KEY_CHARS: usize = 64;

fn pointer(root: &Json<'_>, path: &[usize]) -> String {
    let mut out = String::new();
    let mut node = root;
    for &i in path {
        out.push('/');
        match node {
            Json::Object(members) => {
                let (key, child) = &members[i];
                let mut key: String = key.chars().take(MAX_POINTER_KEY_CHARS).collect();
                if key.len() < members[i].0.len() {
                    key.push('…');
                }
                out.push_str(&key.replace('~', "~0").replace('/', "~1"));
                node = child;
            }
            Json::Array(items) => {
                out.push_str(&i.to_string());
                node = &items[i];
            }
            _ => break,
        }
    }
    out
}

/// Changes about `rate` (0.0..=1.0) of the values below the root, and always at
/// least one when any value qualifies. At most [`MAX_CHANGES`] change, spread
/// over the whole document.
pub fn mutate_value<R: Rng + ?Sized>(
    root: &mut Json<'_>,
    enabled: &[Mutation],
    rate: f64,
    rng: &mut R,
) -> Changes {
    let found = count(root, enabled);
    if found == 0 {
        return Changes::default();
    }
    let rate = rate.clamp(0.0, 1.0);
    let mut picks: Vec<usize> = (0..found).filter(|_| rng.random_bool(rate)).collect();
    if picks.is_empty() {
        picks.push(rng.random_range(0..found));
    }
    if picks.len() > MAX_CHANGES {
        let mut kept: Vec<usize> = rand::seq::index::sample(rng, picks.len(), MAX_CHANGES)
            .into_iter()
            .map(|i| picks[i])
            .collect();
        kept.sort_unstable();
        picks = kept;
    }

    let mut walk = Walk {
        enabled,
        picks: &picks,
        next_pick: 0,
        counter: 0,
        path: Vec::new(),
        made: Vec::new(),
        grown: 0,
        rng,
    };
    walk.walk(root);
    let made = walk.made;
    Changes {
        total: made.len(),
        listed: made
            .iter()
            .take(MAX_LISTED_CHANGES)
            .map(|(path, kind)| MutationChange {
                pointer: pointer(root, path),
                kind: *kind,
            })
            .collect(),
    }
}

fn wrong_type<'a>(value: &Json<'a>) -> Json<'a> {
    match value {
        Json::Null | Json::Removed => Json::String("".into()),
        Json::Bool(b) => Json::String(b.to_string().into()),
        Json::Number(n) => Json::String(n.clone()),
        Json::String(s) => match Json::parse(s.trim().as_bytes()) {
            Ok(Json::Number(n)) => Json::Number(n.into_owned().into()),
            _ => Json::Number(s.chars().count().to_string().into()),
        },
        Json::Array(items) => Json::Object(
            items
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string().into(), v.clone()))
                .collect(),
        ),
        Json::Object(members) => Json::Array(
            members
                .iter()
                .filter(|(_, v)| !matches!(v, Json::Removed))
                .map(|(_, v)| v.clone())
                .collect(),
        ),
    }
}

/// At least [`LONG_STRING_CHARS`] long, and always longer than before.
fn long_string(seed: &str) -> String {
    let unit = if seed.is_empty() { "x" } else { seed };
    let target = LONG_STRING_CHARS.max(seed.chars().count() + 1);
    unit.chars().cycle().take(target).collect()
}

fn odd_chars<R: Rng + ?Sized>(original: &str, rng: &mut R) -> String {
    let odd = ODD.choose(rng).copied().unwrap_or("🦀");
    let boundaries = original.char_indices().count() + 1;
    let at = original
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(original.len()))
        .nth(rng.random_range(0..boundaries))
        .unwrap_or(0);
    let mut out = String::with_capacity(original.len() + odd.len());
    out.push_str(&original[..at]);
    out.push_str(odd);
    out.push_str(&original[at..]);
    out
}

fn report(changes: Changes) -> MutationReport {
    let total = u32::try_from(changes.total).unwrap_or(u32::MAX);
    MutationReport {
        skipped: (total == 0).then(|| NOTHING_APPLIES.to_owned()),
        changes: changes.listed,
        total,
    }
}

const NOTHING_APPLIES: &str = "the JSON has no value the chosen mutations apply to";

fn parse_failure(error: &crate::json::ParseError) -> String {
    if error.reason == crate::json::TOO_DEEP {
        format!(
            "the JSON is nested more than {} levels deep",
            crate::json::MAX_DEPTH
        )
    } else {
        "the body is not valid JSON".to_owned()
    }
}

/// A mutated body and what changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mutated {
    pub body: Vec<u8>,
    pub report: MutationReport,
}

/// Mutates a JSON document. Anything that does not parse as JSON, or has no
/// value below the root to change, is reported as skipped.
pub fn mutate_json<R: Rng + ?Sized>(
    input: &[u8],
    enabled: &[Mutation],
    rate: f64,
    rng: &mut R,
) -> Result<Mutated, MutationReport> {
    let mut doc = Json::parse(input).map_err(|e| MutationReport::skipped(parse_failure(&e)))?;
    let report = report(mutate_value(&mut doc, enabled, rate, rng));
    if report.skipped.is_some() {
        return Err(report);
    }
    Ok(Mutated {
        body: doc.to_json().into_bytes(),
        report,
    })
}

/// A mutation tried on a sample document, for the Rack's preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MutationPreview {
    /// The sample as parsed, indented the same way as `body`.
    pub original: String,
    /// The mutated document, indented.
    pub body: String,
    pub report: MutationReport,
    /// The seed used; set it on the rule to get the same changes every time.
    pub seed: u64,
}

/// Mutates `input` the way a rule with these settings would, with `seed` or a
/// fresh one.
pub fn preview(
    input: &str,
    enabled: &[Mutation],
    rate: f64,
    seed: Option<u64>,
) -> Result<MutationPreview, String> {
    let seed = seed.unwrap_or_else(|| rand::random::<u64>() & crate::rule::MAX_SEED);
    let mut rng = StdRng::seed_from_u64(seed);
    let mut doc = Json::parse(input.as_bytes()).map_err(|e| {
        if e.reason == crate::json::TOO_DEEP {
            format!("the sample {}", &parse_failure(&e)["the JSON ".len()..])
        } else {
            format!("the sample is not valid JSON: {e}")
        }
    })?;
    let original = doc.to_json_pretty();
    let report = report(mutate_value(&mut doc, enabled, rate, &mut rng));
    Ok(MutationPreview {
        original,
        body: doc.to_json_pretty(),
        report,
        seed,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;

    fn rng(seed: u64) -> StdRng {
        StdRng::seed_from_u64(seed)
    }

    fn doc(value: &Value) -> Json<'static> {
        let text: &'static str = Box::leak(value.to_string().into_boxed_str());
        Json::parse(text.as_bytes()).unwrap()
    }

    fn val(doc: &Json<'_>) -> Value {
        serde_json::from_str(&doc.to_json()).unwrap()
    }

    #[test]
    fn each_kind_does_what_it_says() {
        let start = json!({"name": "Ola", "tags": ["a", "b"], "n": 7, "ok": true});
        let only = |kind: Mutation, seed: u64| {
            let mut d = doc(&start);
            let changes = mutate_value(&mut d, &[kind], 1.0, &mut rng(seed));
            assert!(changes.listed.iter().all(|c| c.kind == kind));
            val(&d)
        };

        let v = only(Mutation::Null, 1);
        assert_eq!(v["name"], Value::Null);
        assert_eq!(v["n"], Value::Null);

        assert_eq!(only(Mutation::MissingKey, 1), json!({}));

        let v = only(Mutation::EmptyArray, 1);
        assert_eq!(v["tags"], json!([]));
        assert_eq!(v["name"], "Ola");

        let v = only(Mutation::LongString, 1);
        assert_eq!(
            v["name"].as_str().unwrap().chars().count(),
            LONG_STRING_CHARS
        );
        assert!(v["name"].as_str().unwrap().starts_with("OlaOla"));
        assert_eq!(v["n"], 7);

        let v = only(Mutation::OddChars, 3);
        let name = v["name"].as_str().unwrap();
        assert_ne!(name, "Ola");
        assert!(ODD.iter().any(|odd| name.contains(odd)), "{name:?}");

        let v = only(Mutation::WrongType, 1);
        assert_eq!(v["n"], "7");
        assert_eq!(v["ok"], "true");
        assert_eq!(v["name"], 3);
        assert_eq!(v["tags"], json!({"0": "a", "1": "b"}));
    }

    #[test]
    fn at_least_one_value_changes_even_at_rate_zero() {
        let start = json!({"a": 1, "b": 2});
        let mut d = doc(&start);
        let changes = mutate_value(&mut d, &Mutation::ALL, 0.0, &mut rng(9));
        assert_eq!(changes.total, 1);
        assert_ne!(val(&d), start);
    }

    #[test]
    fn the_root_and_inapplicable_documents_are_left_alone() {
        let mut d = doc(&json!("just a string"));
        assert_eq!(
            mutate_value(&mut d, &Mutation::ALL, 1.0, &mut rng(1)),
            Changes::default()
        );
        let mut d = doc(&json!({"a": 1}));
        assert_eq!(
            mutate_value(&mut d, &[Mutation::EmptyArray], 1.0, &mut rng(1)),
            Changes::default()
        );
        assert_eq!(
            mutate_json(b"<html>", &Mutation::ALL, 0.5, &mut rng(1))
                .unwrap_err()
                .skipped
                .as_deref(),
            Some("the body is not valid JSON")
        );
        assert_eq!(
            mutate_json(b"[]", &Mutation::ALL, 0.5, &mut rng(1))
                .unwrap_err()
                .skipped
                .as_deref(),
            Some(NOTHING_APPLIES)
        );
    }

    #[test]
    fn nothing_but_the_reported_change_moves() {
        let input = br#"{"z":1,"a":12345678901234567890123,"m":1.0,"dup":1,"dup":2,"k":[1,2]}"#;
        let out = mutate_json(input, &[Mutation::EmptyArray], 1.0, &mut rng(1)).unwrap();
        assert_eq!(
            String::from_utf8(out.body).unwrap(),
            r#"{"z":1,"a":12345678901234567890123,"m":1.0,"dup":1,"dup":2,"k":[]}"#
        );
        assert_eq!(out.report.total, 1);
        assert_eq!(out.report.changes[0].pointer, "/k");

        let out = mutate_json(
            br#"{"a":1,"b":2,"c":3}"#,
            &[Mutation::MissingKey],
            0.0,
            &mut rng(5),
        )
        .unwrap();
        let removed = &out.report.changes[0].pointer[1..];
        let v: Value = serde_json::from_slice(&out.body).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 2);
        assert!(v.get(removed).is_none());
    }

    #[test]
    fn pointers_escape_slashes_and_tildes() {
        let mut d = doc(&json!({"a/b": {"c~d": 1}}));
        let changes = mutate_value(&mut d, &[Mutation::MissingKey], 0.0, &mut rng(4));
        assert_eq!(changes.total, 1);
        assert!(["/a~1b", "/a~1b/c~0d"].contains(&changes.listed[0].pointer.as_str()));

        let long = "k".repeat(1000);
        let mut d = doc(&json!({ long.clone(): [1] }));
        let changes = mutate_value(&mut d, &[Mutation::Null], 1.0, &mut rng(1));
        assert_eq!(changes.listed[0].pointer, format!("/{}…", "k".repeat(64)));
    }

    #[test]
    fn only_the_last_of_duplicate_keys_changes() {
        for seed in 0..20 {
            let out =
                mutate_json(br#"{"k":1,"k":2}"#, &[Mutation::Null], 0.0, &mut rng(seed)).unwrap();
            assert_eq!(String::from_utf8(out.body).unwrap(), r#"{"k":1,"k":null}"#);
        }
    }

    #[test]
    fn listing_order_does_not_change_seeded_results() {
        let input = br#"{"a":"x","b":"y","c":"z","d":"w"}"#;
        let a = mutate_json(
            input,
            &[Mutation::OddChars, Mutation::Null],
            0.5,
            &mut rng(7),
        )
        .unwrap();
        let b = mutate_json(
            input,
            &[Mutation::Null, Mutation::OddChars],
            0.5,
            &mut rng(7),
        )
        .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn growth_is_capped() {
        let input = serde_json::to_vec(&vec!["🦀"; 2000]).unwrap();
        let out = mutate_json(&input, &[Mutation::LongString], 1.0, &mut rng(1)).unwrap();
        assert!(
            out.body.len() < MAX_GROWTH_BYTES + 200_000,
            "{}",
            out.body.len()
        );
        assert!(out.report.total >= 1);
        assert_eq!(written_len("a\"\u{1}"), 9);
    }

    #[test]
    fn too_deep_is_named() {
        let deep = "[".repeat(200) + &"]".repeat(200);
        let report = mutate_json(deep.as_bytes(), &Mutation::ALL, 1.0, &mut rng(1)).unwrap_err();
        assert!(report.skipped.unwrap().contains("nested more than 128"));
        let p = preview(&deep, &Mutation::ALL, 1.0, Some(1)).unwrap_err();
        assert!(p.contains("nested more than"), "{p}");
        let ok = preview(r#"{"a":1.0}"#, &Mutation::ALL, 1.0, Some(1)).unwrap();
        assert_eq!(ok.original, "{\n  \"a\": 1.0\n}");
    }

    #[test]
    fn removing_a_duplicate_key_never_uncovers_another() {
        for seed in 0..50 {
            let out = mutate_json(
                br#"{"k":1,"k":2,"z":3}"#,
                &[Mutation::MissingKey],
                0.0,
                &mut rng(seed),
            )
            .unwrap();
            let body = String::from_utf8(out.body).unwrap();
            assert_eq!(body, r#"{"k":1,"k":2}"#, "seed {seed}");
        }
    }

    #[test]
    fn wrong_type_on_big_arrays_counts_towards_growth() {
        let doc = json!({ "a": vec![0; 200_000] });
        let input = serde_json::to_vec(&doc).unwrap();
        for seed in 0..20 {
            let out = mutate_json(&input, &[Mutation::WrongType], 0.0, &mut rng(seed)).unwrap();
            assert!(
                out.body.len() < input.len() + MAX_GROWTH_BYTES,
                "seed {seed}"
            );
        }
    }

    #[test]
    fn long_strings_always_grow() {
        let ten_k = "ab".repeat(LONG_STRING_CHARS / 2);
        assert!(long_string(&ten_k).chars().count() > LONG_STRING_CHARS);
        assert_eq!(long_string("").chars().count(), LONG_STRING_CHARS);
        assert!(long_string("Ola").starts_with("OlaOla"));
    }

    #[test]
    fn nested_picks_inside_a_replaced_value_are_dropped() {
        // Every value is picked; the outer ones replace the inner ones.
        let mut d = doc(&json!({"a": {"b": {"c": 1}}, "d": [1, [2, 3]]}));
        let changes = mutate_value(&mut d, &[Mutation::Null], 1.0, &mut rng(1));
        assert_eq!(changes.total, 2);
        assert_eq!(val(&d), json!({"a": null, "d": null}));
    }

    #[test]
    fn same_seed_same_changes() {
        let input = br#"{"users":[{"id":1,"name":"a"},{"id":2,"name":"b"}],"next":null}"#;
        let a = mutate_json(input, &Mutation::ALL, 0.4, &mut rng(42)).unwrap();
        let b = mutate_json(input, &Mutation::ALL, 0.4, &mut rng(42)).unwrap();
        assert_eq!(a, b);
        let p = preview(
            std::str::from_utf8(input).unwrap(),
            &Mutation::ALL,
            0.4,
            Some(42),
        )
        .unwrap();
        assert_eq!(p.seed, 42);
        assert!(p.body.contains("\n  "), "{}", p.body);
    }

    #[test]
    fn changes_are_capped() {
        let mut d = doc(&Value::Array((0..5000).map(|i| json!(i)).collect()));
        let changes = mutate_value(&mut d, &[Mutation::Null], 1.0, &mut rng(1));
        assert_eq!(changes.total, MAX_CHANGES);
        // Spread over the whole array, not bunched at the start.
        let last: usize = changes.listed.last().unwrap().pointer[1..].parse().unwrap();
        assert!(last > 100, "{last}");
        let nulls = val(&d)
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v.is_null())
            .count();
        assert_eq!(nulls, MAX_CHANGES);
        let input = serde_json::to_vec(&(0..100).collect::<Vec<_>>()).unwrap();
        let out = mutate_json(&input, &[Mutation::Null], 1.0, &mut rng(1)).unwrap();
        assert_eq!(out.report.total, 100);
        assert_eq!(out.report.changes.len(), MAX_LISTED_CHANGES);
    }

    fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(|n| json!(n)),
            any::<f64>()
                .prop_filter("finite", |f| f.is_finite())
                .prop_map(|f| json!(f)),
            "\\PC{0,12}".prop_map(Value::String),
        ];
        leaf.prop_recursive(5, 64, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
                prop::collection::vec(("\\PC{0,6}", inner), 0..6)
                    .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
            ]
        })
    }

    fn arb_kinds() -> impl Strategy<Value = Vec<Mutation>> {
        prop::sample::subsequence(Mutation::ALL.to_vec(), 1..=6)
    }

    proptest! {
        #[test]
        fn always_emits_valid_json(start in arb_json(), kinds in arb_kinds(), rate in 0.0f64..=1.0, seed: u64) {
            let input = serde_json::to_vec(&start).unwrap();
            match mutate_json(&input, &kinds, rate, &mut rng(seed)) {
                Ok(out) => {
                    let parsed: Value = serde_json::from_slice(&out.body).unwrap();
                    prop_assert!(out.report.total >= 1);
                    prop_assert!(out.report.changes.iter().all(|c| kinds.contains(&c.kind)));
                    prop_assert_ne!(parsed, start);
                }
                Err(report) => prop_assert!(report.skipped.is_some()),
            }
        }

        #[test]
        fn never_panics_on_arbitrary_bytes(input in prop::collection::vec(any::<u8>(), 0..256), seed: u64) {
            if let Ok(out) = mutate_json(&input, &Mutation::ALL, 0.5, &mut rng(seed)) {
                prop_assert!(Json::parse(&out.body).is_ok());
            }
        }
    }
}
