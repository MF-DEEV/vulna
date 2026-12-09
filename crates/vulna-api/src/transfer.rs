//! Moving a scenario between projects: export it with the Rack rules it uses,
//! and import such a file in one step.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vulna_core::{BlockAction, RuleConfig, RuleSet, ScenarioConfig, scenario::PRESET_PREFIX};

use crate::{error::ApiError, store::Saved};

/// What an export holds and an import takes: `[[rule]]` and `[[scenario]]`
/// tables, as in `vulna.toml`, or the same as JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    #[serde(default, rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleConfig>,
    #[serde(default, rename = "scenario")]
    pub scenarios: Vec<ScenarioConfig>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Toml,
    Json,
}

/// A scenario file to import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ImportRequest {
    /// The file: `vulna.toml` tables (`[[scenario]]`, and `[[rule]]` for the
    /// rules it uses), or the same as JSON (`{"scenario": [...], "rule": [...]}`).
    pub text: String,
    /// Take free ids for a scenario or rule whose id is already in use with
    /// other settings, instead of refusing the import.
    #[serde(default)]
    #[ts(optional)]
    pub rename: Option<bool>,
}

/// What an import added.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ImportResult {
    pub scenario: ScenarioConfig,
    /// The project already had this exact scenario, so nothing was added for it.
    pub unchanged: bool,
    /// Rack rules added for the scenario, switched off.
    pub added_rules: Vec<RuleConfig>,
    /// Rules the scenario uses that the Rack already had with the same settings.
    pub reused_rules: Vec<String>,
    /// Rules in the file that the scenario doesn't use, left out.
    pub skipped_rules: Vec<String>,
}

/// The scenario and the Rack rules its blocks use, in the order they are used.
#[must_use]
pub fn bundle(scenario: &ScenarioConfig, rack: &[RuleConfig]) -> Bundle {
    let mut rules: Vec<RuleConfig> = Vec::new();
    for id in referenced(scenario) {
        if rules.iter().any(|r| &r.id == id) {
            continue;
        }
        if let Some(rule) = rack.iter().find(|r| &r.id == id) {
            rules.push(rule.clone());
        }
    }
    Bundle {
        rules,
        scenarios: vec![scenario.clone()],
    }
}

/// The bundle as a file in `format`.
pub fn render(bundle: &Bundle, format: Format) -> Result<String, ApiError> {
    match format {
        Format::Json => serde_json::to_string_pretty(bundle)
            .map(|mut text| {
                text.push('\n');
                text
            })
            .map_err(|e| ApiError::internal(format!("failed to write the export: {e}"))),
        Format::Toml => toml::to_string(bundle)
            .map(|text| {
                format!(
                    "# A Vulna scenario. Import it in the panel, or paste these tables into vulna.toml.\n\n{text}"
                )
            })
            .map_err(|e| ApiError::internal(format!("failed to write the export: {e}"))),
    }
}

/// The rest of a `vulna.toml`, which an import leaves alone, so a whole
/// project file can be imported for its scenario.
const CONFIG_KEYS: [&str; 8] = [
    "seed", "armed", "proxy", "panel", "capture", "frontend", "device", "upstream",
];

/// Reads a TOML or JSON file: JSON when it starts with `{` (after any byte
/// order mark).
pub fn parse(text: &str) -> Result<Bundle, ApiError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bundle = if text.trim_start().starts_with('{') {
        let mut value: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text)
            .map_err(|e| ApiError::invalid(format!("the file is not valid JSON: {e}")))?;
        value.retain(|key, _| !CONFIG_KEYS.contains(&key.as_str()));
        serde_json::from_value::<Bundle>(serde_json::Value::Object(value))
            .map_err(|e| ApiError::invalid(format!("the file is not a scenario in JSON: {e}")))?
    } else {
        let mut table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
            if serde_json::from_str::<serde_json::Value>(text).is_ok() {
                return ApiError::invalid(
                    "a JSON file has to be an object with `scenario` (and `rule`)",
                );
            }
            let line = e
                .span()
                .map(|span| text[..span.start.min(text.len())].matches('\n').count() + 1);
            ApiError::invalid(format!(
                "the file is not valid TOML{}: {}",
                line.map_or_else(String::new, |l| format!(" (line {l})")),
                e.message()
            ))
        })?;
        table.retain(|key, _| !CONFIG_KEYS.contains(&key));
        table.try_into::<Bundle>().map_err(|e| {
            ApiError::invalid(format!(
                "the file is not a scenario in TOML: {}",
                e.message()
            ))
        })?
    };
    match bundle.scenarios.len() {
        1 => {}
        0 => return Err(ApiError::invalid("the file holds no `[[scenario]]`")),
        n => {
            return Err(ApiError::invalid(format!(
                "the file holds {n} scenarios; import them one at a time"
            )));
        }
    }
    // Checked on their own first, so a broken rule is named as such.
    RuleSet::new(bundle.rules.clone()).map_err(|e| {
        let field = e.field();
        ApiError::invalid(e.to_string()).at(field, None)
    })?;
    Ok(bundle)
}

/// Adds the bundle's scenario and the rules it uses to `saved`.
///
/// A rule the Rack already has with the same settings is reused. A new one is
/// added switched off: it fires inside its blocks either way, and turning it
/// on in the Rack stays a choice. A scenario or rule whose id is taken by
/// something else is refused, or with `rename` takes the next free id
/// (`id-2`, `id-3`...), with the scenario's references following.
pub fn import(saved: &mut Saved, bundle: Bundle, rename: bool) -> Result<ImportResult, ApiError> {
    let Bundle { rules, scenarios } = bundle;
    let mut scenario = scenarios
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::invalid("the file holds no `[[scenario]]`"))?;
    let used: HashSet<String> = referenced(&scenario).cloned().collect();

    let mut added: Vec<RuleConfig> = Vec::new();
    let mut reused: Vec<String> = Vec::new();
    let mut renamed: Vec<(String, String)> = Vec::new();
    for rule in rules.iter().filter(|r| used.contains(&r.id)) {
        let off = RuleConfig {
            enabled: false,
            ..rule.clone()
        };
        match saved.rules.iter().find(|r| r.id == rule.id) {
            None => added.push(off),
            Some(existing) if same_settings(existing, rule) => reused.push(rule.id.clone()),
            Some(_) if rename => {
                let taken: HashSet<&str> = saved
                    .rules
                    .iter()
                    .chain(&added)
                    .map(|r| r.id.as_str())
                    .chain(rules.iter().map(|r| r.id.as_str()))
                    .collect();
                let id = free_id(&rule.id, &taken);
                renamed.push((rule.id.clone(), id.clone()));
                added.push(RuleConfig { id, ..off });
            }
            Some(_) => {
                return Err(ApiError::conflict(format!(
                    "the Rack already has a rule `{}` with other settings; import under new ids, or change or remove that rule first",
                    rule.id
                ))
                .at(Some("rules"), None));
            }
        }
    }
    for block in &mut scenario.blocks {
        if let BlockAction::Rules { rules } = &mut block.action {
            for id in rules.iter_mut() {
                if let Some((_, to)) = renamed.iter().find(|(from, _)| from == id) {
                    id.clone_from(to);
                }
            }
        }
    }

    // A reference to a rule neither the file nor the Rack has is named here,
    // since the store would read it as a rule edit taking a rule away.
    let known: HashSet<&str> = saved
        .rules
        .iter()
        .chain(&added)
        .map(|r| r.id.as_str())
        .collect();
    for (index, block) in scenario.blocks.iter().enumerate() {
        if let BlockAction::Rules { rules } = &block.action
            && let Some(missing) = rules.iter().find(|id| !known.contains(id.as_str()))
        {
            return Err(ApiError::invalid(format!(
                "scenario `{}`, block {}: there is no rule `{missing}` in the file or in the Rack",
                scenario.id,
                index + 1
            ))
            .at(Some("rules"), Some(index)));
        }
    }

    // A preset comes in as a scenario of the user's, under its name.
    if scenario.id.starts_with(PRESET_PREFIX) {
        scenario.id.drain(..PRESET_PREFIX.len());
    }
    let ids: HashSet<&str> = saved.scenarios.iter().map(|s| s.id.as_str()).collect();
    // The same scenario again changes nothing.
    let same = saved.scenarios.contains(&scenario);
    if ids.contains(scenario.id.as_str()) && !same {
        if !rename {
            return Err(ApiError::conflict(format!(
                "scenario `{}` already exists with other settings; import under a new id, or rename or delete it first",
                scenario.id
            ))
            .at(Some("id"), None));
        }
        scenario.id = free_id(&scenario.id, &ids);
    }

    saved.rules.extend(added.iter().cloned());
    if !same {
        saved.scenarios.push(scenario.clone());
    }
    Ok(ImportResult {
        scenario,
        unchanged: same,
        added_rules: added,
        reused_rules: reused,
        skipped_rules: rules
            .iter()
            .filter(|r| !used.contains(&r.id))
            .map(|r| r.id.clone())
            .collect(),
    })
}

/// Rack rule ids the scenario's blocks use, in order, repeats included.
fn referenced(scenario: &ScenarioConfig) -> impl Iterator<Item = &String> {
    scenario.blocks.iter().flat_map(|b| match &b.action {
        BlockAction::Rules { rules } => rules.as_slice(),
        BlockAction::Inline(_) => &[],
    })
}

/// Equal apart from the on/off switch, which a scenario doesn't depend on.
fn same_settings(a: &RuleConfig, b: &RuleConfig) -> bool {
    RuleConfig {
        enabled: b.enabled,
        ..a.clone()
    } == *b
}

/// `base-2`, `base-3`... the first not in `taken`, cut to fit the 64
/// characters an id may have.
fn free_id(base: &str, taken: &HashSet<&str>) -> String {
    let mut n: u64 = 2;
    loop {
        let suffix = format!("-{n}");
        let head: String = base.chars().take(64 - suffix.len()).collect();
        let id = format!("{head}{suffix}");
        if !taken.contains(&id.as_str()) {
            return id;
        }
        n += 1;
    }
}

/// A file name for an export: the id with anything unusual replaced.
#[must_use]
pub fn file_name(id: &str, format: Format) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let ext = match format {
        Format::Toml => "toml",
        Format::Json => "json",
    };
    format!("vulna-scenario-{safe}.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
status = 500

[[rule]]
id = "unused"
module = "offline"

[[scenario]]
id = "ride"
[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 1000
rules = ["orders-500"]
"#;

    fn rack_rule(status: u16) -> RuleConfig {
        let mut bundle = parse(FILE).unwrap();
        let mut rule = bundle.rules.remove(0);
        rule.module = vulna_core::Module::Error { status, body: None };
        rule
    }

    #[test]
    fn exports_round_trip_in_both_formats() {
        let bundle = parse(FILE).unwrap();
        let rack = bundle.rules.clone();
        let out = super::bundle(&bundle.scenarios[0], &rack);
        assert_eq!(out.rules.len(), 1, "only the rules the scenario uses");
        for format in [Format::Toml, Format::Json] {
            let text = render(&out, format).unwrap();
            assert_eq!(parse(&text).unwrap(), out, "{text}");
        }
        assert!(
            render(&out, Format::Toml)
                .unwrap()
                .starts_with("# A Vulna scenario")
        );
    }

    #[test]
    fn imports_new_rules_switched_off_and_reuses_equal_ones() {
        let mut saved = Saved::default();
        let result = import(&mut saved, parse(FILE).unwrap(), false).unwrap();
        assert_eq!(result.scenario.id, "ride");
        assert_eq!(result.added_rules.len(), 1);
        assert!(!saved.rules[0].enabled);
        assert_eq!(result.skipped_rules, ["unused"]);

        // The same file again, with a new scenario id: the rule is reused.
        let mut again = parse(FILE).unwrap();
        again.scenarios[0].id = "ride-2".into();
        let result = import(&mut saved, again, false).unwrap();
        assert_eq!(result.reused_rules, ["orders-500"]);
        assert_eq!(saved.rules.len(), 1);
    }

    #[test]
    fn refuses_clashes_unless_renaming() {
        let mut saved = Saved {
            rules: vec![rack_rule(503)],
            scenarios: vec![parse(FILE).unwrap().scenarios.remove(0)],
        };
        let err = import(&mut saved.clone(), parse(FILE).unwrap(), false).unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::CONFLICT);
        assert_eq!(err.field, Some("rules"));

        let result = import(&mut saved, parse(FILE).unwrap(), true).unwrap();
        assert_eq!(result.scenario.id, "ride-2");
        assert_eq!(result.added_rules[0].id, "orders-500-2");
        assert_eq!(
            result.scenario.blocks[0].action,
            BlockAction::Rules {
                rules: vec!["orders-500-2".into()]
            }
        );
        assert_eq!(saved.rules.len(), 2);
    }

    #[test]
    fn a_preset_comes_in_under_its_own_name() {
        let preset = vulna_core::scenario::presets::get("preset:bad-deploy").unwrap();
        let text = render(&super::bundle(preset, &[]), Format::Toml).unwrap();
        let mut saved = Saved::default();
        let result = import(&mut saved, parse(&text).unwrap(), false).unwrap();
        assert_eq!(result.scenario.id, "bad-deploy");
        // The same file again is the same scenario: nothing to add.
        assert!(
            import(&mut saved, parse(&text).unwrap(), false)
                .unwrap()
                .unchanged
        );
        assert_eq!(saved.scenarios.len(), 1);
        // A changed copy under that name needs a new id.
        let changed = text.replace("delay_ms = 300", "delay_ms = 301");
        let err = import(&mut saved, parse(&changed).unwrap(), false).unwrap_err();
        assert_eq!(err.field, Some("id"));
        let result = import(&mut saved, parse(&changed).unwrap(), true).unwrap();
        assert_eq!(result.scenario.id, "bad-deploy-2");
    }

    #[test]
    fn a_whole_project_file_imports_for_its_scenario() {
        let project = format!(
            "\u{feff}seed = 4\narmed = true\n[proxy]\nlisten = \"127.0.0.1:9\"\n[frontend]\nurl = \"http://localhost:5173\"\n[device]\nscreenshots = true\n[[upstream]]\nname = \"api\"\nurl = \"http://x\"\n{FILE}"
        );
        let bundle = parse(&project).unwrap();
        assert_eq!(bundle.scenarios[0].id, "ride");
        let json = format!("\u{feff}{}", render(&bundle, Format::Json).unwrap());
        assert_eq!(parse(&json).unwrap(), bundle);
    }

    #[test]
    fn reports_files_that_are_not_scenarios() {
        let message = |text: &str| parse(text).unwrap_err().message;
        assert!(message("seed = 1\nnope = = 1").starts_with("the file is not valid TOML (line 2)"));
        assert!(message("{\"scenario\": 3}").contains("not a scenario in JSON"));
        assert!(message("{\"scenario\": [").contains("not valid JSON"));
        assert!(message("[1, 2]").contains("has to be an object"));
        assert!(message("[[rule]]\nid = 3\n").contains("not a scenario in TOML"));
        assert_eq!(message(""), "the file holds no `[[scenario]]`");
        assert!(
            message("[[scenario]]\nid = \"a\"\n[[scenario]]\nid = \"b\"\n").contains("2 scenarios")
        );
        assert!(message("[[scenario]]\nid = \"a\"\nloops = true\n").contains("loops"));
        let bad_rule =
            "[[rule]]\nid = \"x\"\nmodule = \"error\"\nstatus = 200\n[[scenario]]\nid = \"a\"\n";
        let err = parse(bad_rule).unwrap_err();
        assert_eq!(err.field, Some("status"));
    }

    #[test]
    fn free_ids_fit_the_limit() {
        let long = "x".repeat(64);
        let id = free_id(&long, &HashSet::new());
        assert_eq!(id.len(), 64);
        assert!(id.ends_with("-2"));
        assert_eq!(free_id("a", &HashSet::from(["a-2"])), "a-3");
        assert_eq!(
            file_name("preset:bad deploy", Format::Json),
            "vulna-scenario-preset-bad-deploy.json"
        );
    }
}
