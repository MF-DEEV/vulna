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
/// Larger bodies pass through untouched.
pub const MAX_MUTATE_BYTES: usize = 8 * 1024 * 1024;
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

    fn applies_to(self, value: &Json, in_object: bool) -> bool {
        match self {
            Self::Null => !value.is_null(),
            Self::WrongType => true,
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

struct Candidate {
    /// Child indexes from the root; object members count by position.
    path: Vec<usize>,
    pointer: String,
    kinds: Vec<Mutation>,
}

fn escape(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

/// Every value below the root that at least one enabled mutation applies to,
/// in document order.
fn candidates(
    value: &Json,
    path: &mut Vec<usize>,
    pointer: &str,
    enabled: &[Mutation],
    out: &mut Vec<Candidate>,
) {
    let mut visit = |index: usize, child: &Json, child_pointer: String, in_object: bool| {
        path.push(index);
        let kinds: Vec<Mutation> = enabled
            .iter()
            .copied()
            .filter(|k| k.applies_to(child, in_object))
            .collect();
        if !kinds.is_empty() {
            out.push(Candidate {
                path: path.clone(),
                pointer: child_pointer.clone(),
                kinds,
            });
        }
        candidates(child, path, &child_pointer, enabled, out);
        path.pop();
    };
    match value {
        Json::Object(members) => {
            for (i, (key, child)) in members.iter().enumerate() {
                visit(i, child, format!("{pointer}/{}", escape(key)), true);
            }
        }
        Json::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                visit(i, child, format!("{pointer}/{i}"), false);
            }
        }
        _ => {}
    }
}

fn child_mut<'a>(root: &'a mut Json, path: &[usize]) -> Option<&'a mut Json> {
    path.iter().try_fold(root, |node, &i| match node {
        Json::Array(items) => items.get_mut(i),
        Json::Object(members) => members.get_mut(i).map(|(_, v)| v),
        _ => None,
    })
}

/// Changes about `rate` (0.0..=1.0) of the values below the root, and always at
/// least one when any value qualifies. Returns the changes in document order.
pub fn mutate_value<R: Rng + ?Sized>(
    root: &mut Json,
    enabled: &[Mutation],
    rate: f64,
    rng: &mut R,
) -> Vec<MutationChange> {
    let mut found = Vec::new();
    candidates(root, &mut Vec::new(), "", enabled, &mut found);
    if found.is_empty() {
        return Vec::new();
    }
    let rate = rate.clamp(0.0, 1.0);
    let mut picked: Vec<usize> = (0..found.len()).filter(|_| rng.random_bool(rate)).collect();
    if picked.is_empty() {
        picked.push(rng.random_range(0..found.len()));
    }

    let mut done_paths: Vec<&[usize]> = Vec::new();
    let mut changes: Vec<MutationChange> = Vec::new();
    for index in picked {
        if changes.len() >= MAX_CHANGES {
            break;
        }
        let candidate = &found[index];
        // A value inside one that was already changed is gone or replaced.
        if done_paths.iter().any(|p| candidate.path.starts_with(p)) {
            continue;
        }
        let Some(&kind) = candidate.kinds.choose(rng) else {
            continue;
        };
        let Some(value) = child_mut(root, &candidate.path) else {
            continue;
        };
        *value = match kind {
            Mutation::Null => Json::Null,
            // Removed members are skipped when the document is written.
            Mutation::MissingKey => Json::Removed,
            Mutation::WrongType => wrong_type(value),
            Mutation::EmptyArray => Json::Array(Vec::new()),
            Mutation::LongString => Json::String(long_string(value.as_str().unwrap_or_default())),
            Mutation::OddChars => Json::String(odd_chars(value.as_str().unwrap_or_default(), rng)),
        };
        done_paths.push(&candidate.path);
        changes.push(MutationChange {
            pointer: candidate.pointer.clone(),
            kind,
        });
    }
    changes
}

fn wrong_type(value: &Json) -> Json {
    match value {
        Json::Null | Json::Removed => Json::String(String::new()),
        Json::Bool(b) => Json::String(b.to_string()),
        Json::Number(n) => Json::String(n.clone()),
        Json::String(s) => match Json::parse(s.trim().as_bytes()) {
            Ok(number @ Json::Number(_)) => number,
            _ => Json::Number(s.chars().count().to_string()),
        },
        Json::Array(items) => Json::Object(
            items
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v.clone()))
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

fn long_string(seed: &str) -> String {
    let unit = if seed.is_empty() { "x" } else { seed };
    unit.chars().cycle().take(LONG_STRING_CHARS).collect()
}

fn odd_chars<R: Rng + ?Sized>(original: &str, rng: &mut R) -> String {
    let odd = ODD.choose(rng).copied().unwrap_or("🦀");
    let boundaries: Vec<usize> = original
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(original.len()))
        .collect();
    let at = boundaries.choose(rng).copied().unwrap_or(0);
    let mut out = String::with_capacity(original.len() + odd.len());
    out.push_str(&original[..at]);
    out.push_str(odd);
    out.push_str(&original[at..]);
    out
}

fn report(changes: Vec<MutationChange>) -> MutationReport {
    let total = u32::try_from(changes.len()).unwrap_or(u32::MAX);
    let mut listed = changes;
    listed.truncate(MAX_LISTED_CHANGES);
    MutationReport {
        skipped: (total == 0).then(|| NOTHING_APPLIES.to_owned()),
        changes: listed,
        total,
    }
}

const NOTHING_APPLIES: &str = "the JSON has no value the chosen mutations apply to";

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
    let mut doc =
        Json::parse(input).map_err(|_| MutationReport::skipped("the body is not valid JSON"))?;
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
    let mut doc =
        Json::parse(input.as_bytes()).map_err(|e| format!("the sample is not valid JSON: {e}"))?;
    let report = report(mutate_value(&mut doc, enabled, rate, &mut rng));
    Ok(MutationPreview {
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

    fn doc(value: &Value) -> Json {
        Json::parse(value.to_string().as_bytes()).unwrap()
    }

    fn val(doc: &Json) -> Value {
        serde_json::from_str(&doc.to_json()).unwrap()
    }

    #[test]
    fn each_kind_does_what_it_says() {
        let start = json!({"name": "Ola", "tags": ["a", "b"], "n": 7, "ok": true});
        let only = |kind: Mutation, seed: u64| {
            let mut d = doc(&start);
            let changes = mutate_value(&mut d, &[kind], 1.0, &mut rng(seed));
            assert!(changes.iter().all(|c| c.kind == kind));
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
        assert_eq!(changes.len(), 1);
        assert_ne!(val(&d), start);
    }

    #[test]
    fn the_root_and_inapplicable_documents_are_left_alone() {
        let mut d = doc(&json!("just a string"));
        assert_eq!(mutate_value(&mut d, &Mutation::ALL, 1.0, &mut rng(1)), []);
        let mut d = doc(&json!({"a": 1}));
        assert_eq!(
            mutate_value(&mut d, &[Mutation::EmptyArray], 1.0, &mut rng(1)),
            []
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
        assert_eq!(changes.len(), 1);
        assert!(["/a~1b", "/a~1b/c~0d"].contains(&changes[0].pointer.as_str()));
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
        assert_eq!(changes.len(), MAX_CHANGES);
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
