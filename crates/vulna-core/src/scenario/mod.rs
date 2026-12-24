//! Scenarios: timed sequences of disturbances.
//!
//! A scenario lays blocks out on three tracks (network, API, data). Each block
//! turns a disturbance on from `start_ms` for `duration_ms`: either one of its
//! own, written like a rule without an id, or Rack rules referenced by id. The
//! [`Player`] walks a scenario's timeline and hands the blocks active at the
//! playhead to the [`Engine`](crate::Engine), which evaluates them ahead of the
//! Rack's rules.

mod player;
pub mod presets;

use std::{collections::HashSet, fmt, sync::Arc};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use player::{Playback, PlaybackState, Player, PlayerError};

use crate::{
    mutate::Mutation,
    rule::{
        DropMode, HeaderMatch, MAX_SEED, Module, ModuleFields, ModuleKind, NetworkProfile, Percent,
        Rule, RuleConfig, RuleError, RuleSet, validate_id,
    },
};

/// Upper bound for a block's start and end and a scenario's length: one day.
/// It keeps every time exact as a JavaScript number in the panel.
pub const MAX_SCENARIO_MS: u64 = 86_400_000;

/// Ids of the built-in presets start with this; user scenarios may not.
pub const PRESET_PREFIX: &str = "preset:";

/// Longest `name` a scenario or block may carry, in characters.
pub const MAX_NAME_CHARS: usize = 80;

/// Longest `description`, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 500;

/// A row of the timeline. Tracks only lay blocks out; any module can sit on
/// any track. Blocks on one track may not overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Track {
    Network,
    Api,
    Data,
}

impl Track {
    pub const ALL: [Self; 3] = [Self::Network, Self::Api, Self::Data];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Api => "api",
            Self::Data => "data",
        }
    }
}

impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Network => "network",
            Self::Api => "API",
            Self::Data => "data",
        })
    }
}

/// A scenario as it appears in `vulna.toml` (`[[scenario]]`) and in the
/// control API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ScenarioConfig {
    /// Same characters as a rule id. Ids starting with `preset:` belong to the
    /// built-in presets.
    pub id: String,
    /// Display name; the id when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// Start over from the beginning after the end.
    #[serde(default, rename = "loop")]
    pub looping: bool,
    /// How long one pass takes; the end of the last block when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub length_ms: Option<u64>,
    /// Seeds the scenario's probabilities, jitter and mutations, so a run
    /// repeats when the same requests come at the same moments. The global
    /// `seed` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seed: Option<u64>,
    #[serde(default, rename = "block")]
    pub blocks: Vec<BlockConfig>,
}

/// One block on a scenario's timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(try_from = "RawBlock")]
#[ts(export)]
pub struct BlockConfig {
    /// Label shown on the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    pub track: Track,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub action: BlockAction,
}

/// What a block turns on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum BlockAction {
    /// Rack rules by id, with their own match and parameters. They fire while
    /// the block is active whether or not they are switched on in the Rack.
    Rules { rules: Vec<String> },
    /// A disturbance of the block's own, written like a rule without `id` and
    /// `enabled`.
    Inline(Disturbance),
}

/// A rule's match, probability and module, without an id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Disturbance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub method: Option<String>,
    #[serde(default = "match_all_paths")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub header: Option<HeaderMatch>,
    #[serde(default)]
    pub probability: Percent,
    #[serde(flatten)]
    pub module: Module,
}

impl Disturbance {
    /// The disturbance as a rule with `id`, switched on.
    #[must_use]
    pub fn to_rule(&self, id: String) -> RuleConfig {
        RuleConfig {
            id,
            enabled: true,
            method: self.method.clone(),
            path: self.path.clone(),
            header: self.header.clone(),
            probability: self.probability,
            module: self.module.clone(),
        }
    }
}

fn match_all_paths() -> String {
    "**".to_owned()
}

/// Flat, strict shape of a block on the wire; see [`RawRule`](crate::rule).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBlock {
    #[serde(default)]
    name: Option<String>,
    track: Track,
    start_ms: u64,
    duration_ms: u64,
    #[serde(default)]
    rules: Option<Vec<String>>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    header: Option<HeaderMatch>,
    #[serde(default)]
    probability: Option<Percent>,
    #[serde(default)]
    module: Option<ModuleKind>,
    delay_ms: Option<u64>,
    jitter_ms: Option<u64>,
    status: Option<u16>,
    body: Option<String>,
    mutations: Option<Vec<Mutation>>,
    rate: Option<f64>,
    seed: Option<u64>,
    mode: Option<DropMode>,
    after_bytes: Option<u64>,
    after_ms: Option<u64>,
    profile: Option<NetworkProfile>,
    down_kbps: Option<u64>,
    up_kbps: Option<u64>,
    latency_ms: Option<u64>,
}

impl TryFrom<RawBlock> for BlockConfig {
    type Error = String;

    fn try_from(raw: RawBlock) -> Result<Self, Self::Error> {
        let subject = match &raw.name {
            Some(name) => format!("block `{name}`"),
            None => "block".to_owned(),
        };
        let fields = ModuleFields {
            delay_ms: raw.delay_ms,
            jitter_ms: raw.jitter_ms,
            status: raw.status,
            body: raw.body,
            mutations: raw.mutations,
            rate: raw.rate,
            seed: raw.seed,
            mode: raw.mode,
            after_bytes: raw.after_bytes,
            after_ms: raw.after_ms,
            profile: raw.profile,
            down_kbps: raw.down_kbps,
            up_kbps: raw.up_kbps,
            latency_ms: raw.latency_ms,
        };
        let action = match (raw.rules, raw.module) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{subject}: `rules` and `module` don't go together; reference Rack rules or describe a module"
                ));
            }
            (None, None) => {
                return Err(format!("{subject}: needs `module` or `rules`"));
            }
            (Some(rules), None) => {
                let matcher = [
                    ("method", raw.method.is_some()),
                    ("path", raw.path.is_some()),
                    ("header", raw.header.is_some()),
                    ("probability", raw.probability.is_some()),
                ];
                if let Some(field) = matcher
                    .iter()
                    .find_map(|(field, set)| set.then_some(*field))
                    .or_else(|| fields.present().next())
                {
                    return Err(format!(
                        "{subject}: `{field}` does not apply to a block that references rules"
                    ));
                }
                BlockAction::Rules { rules }
            }
            (None, Some(kind)) => BlockAction::Inline(Disturbance {
                method: raw.method,
                path: raw.path.unwrap_or_else(match_all_paths),
                header: raw.header,
                probability: raw.probability.unwrap_or_default(),
                module: fields.build(kind, &subject, "blocks")?,
            }),
        };
        Ok(Self {
            name: raw.name,
            track: raw.track,
            start_ms: raw.start_ms,
            duration_ms: raw.duration_ms,
            action,
        })
    }
}

impl BlockConfig {
    /// Where the block stops, exclusive.
    #[must_use]
    pub fn end_ms(&self) -> u64 {
        self.start_ms.saturating_add(self.duration_ms)
    }

    #[must_use]
    pub fn is_active_at(&self, position_ms: u64) -> bool {
        self.start_ms <= position_ms && position_ms < self.end_ms()
    }
}

/// Where in a scenario a fired rule came from, for events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScenarioSource {
    /// The scenario's id.
    pub scenario: String,
    /// The block's position in the scenario's `block` list, from 0.
    pub block: u32,
    pub track: Track,
    /// The block's label, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ScenarioError {
    #[error("scenario id must not be empty")]
    EmptyId,
    #[error("scenario id `{0}` may only use letters, digits, `-`, `_`, `.` and `:` (at most 64)")]
    InvalidId(String),
    #[error(
        "scenario id `{0}` may not start with `{PRESET_PREFIX}`, which is kept for the presets"
    )]
    ReservedId(String),
    #[error("duplicate scenario id `{0}`")]
    DuplicateId(String),
    /// Something about the scenario as a whole, such as `length_ms`.
    #[error("scenario `{scenario}`: {reason}")]
    Invalid {
        scenario: String,
        field: &'static str,
        reason: String,
    },
    /// Blocks are numbered from 1.
    #[error("scenario `{scenario}`, block {block}: {reason}")]
    Block {
        scenario: String,
        block: usize,
        /// The key at fault, when it is one key.
        field: Option<&'static str>,
        reason: String,
    },
    #[error("scenario `{scenario}`, block {block}: there is no rule `{rule}`")]
    MissingRule {
        scenario: String,
        block: usize,
        rule: String,
    },
    #[error("scenario `{scenario}`: blocks {first} and {second} overlap on the {track} track")]
    Overlap {
        scenario: String,
        track: Track,
        first: usize,
        second: usize,
    },
}

impl ScenarioError {
    /// The key at fault, as written in `vulna.toml`, when it is one key.
    #[must_use]
    pub fn field(&self) -> Option<&'static str> {
        match self {
            Self::EmptyId | Self::InvalidId(_) | Self::ReservedId(_) | Self::DuplicateId(_) => {
                Some("id")
            }
            Self::Invalid { field, .. } => Some(field),
            Self::Block { field, .. } => *field,
            Self::MissingRule { .. } => Some("rules"),
            Self::Overlap { .. } => Some("start_ms"),
        }
    }

    /// The position of the block at fault in the `block` list, from 0. For
    /// an overlap, the later of the two blocks.
    #[must_use]
    pub fn block(&self) -> Option<usize> {
        match self {
            Self::Block { block, .. } | Self::MissingRule { block, .. } => Some(block - 1),
            Self::Overlap { second, .. } => Some(second - 1),
            _ => None,
        }
    }
}

impl ScenarioConfig {
    /// The display name: `name`, or the id.
    #[must_use]
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    #[must_use]
    pub fn is_preset(&self) -> bool {
        self.id.starts_with(PRESET_PREFIX)
    }

    /// Where the last block ends; 0 without blocks.
    #[must_use]
    pub fn end_ms(&self) -> u64 {
        self.blocks
            .iter()
            .map(BlockConfig::end_ms)
            .max()
            .unwrap_or(0)
    }

    /// How long one pass takes.
    #[must_use]
    pub fn length_ms(&self) -> u64 {
        self.length_ms.unwrap_or_else(|| self.end_ms())
    }

    /// The blocks active at `position_ms`, in precedence order: by track
    /// (network, API, data), then by position in the list.
    #[must_use]
    pub fn active_at(&self, position_ms: u64) -> Vec<usize> {
        let mut active: Vec<usize> = (0..self.blocks.len())
            .filter(|&i| self.blocks[i].is_active_at(position_ms))
            .collect();
        active.sort_by_key(|&i| self.blocks[i].track);
        active
    }

    /// The first moment after `position_ms` at which a block starts or ends,
    /// or the end of the pass, whichever comes first. `None` at or past the
    /// end.
    #[must_use]
    pub fn next_change_after(&self, position_ms: u64) -> Option<u64> {
        let length = self.length_ms();
        if position_ms >= length {
            return None;
        }
        let next = self
            .blocks
            .iter()
            .flat_map(|b| [b.start_ms, b.end_ms()])
            .filter(|&t| t > position_ms)
            .min()
            .map_or(length, |t| t.min(length));
        Some(next)
    }

    /// Checks the scenario against `rules`, the rules it may reference.
    pub fn validate(&self, rules: &RuleSet) -> Result<(), ScenarioError> {
        let id = &self.id;
        match validate_id(id) {
            Ok(()) => {}
            Err(RuleError::EmptyId) => return Err(ScenarioError::EmptyId),
            Err(_) => return Err(ScenarioError::InvalidId(id.clone())),
        }
        let invalid = |field: &'static str, reason: String| ScenarioError::Invalid {
            scenario: id.clone(),
            field,
            reason,
        };
        if let Some(name) = &self.name {
            check_name(name).map_err(|reason| invalid("name", reason))?;
        }
        if let Some(description) = &self.description
            && description.chars().count() > MAX_DESCRIPTION_CHARS
        {
            return Err(invalid(
                "description",
                format!("`description` must be at most {MAX_DESCRIPTION_CHARS} characters"),
            ));
        }
        if let Some(seed) = self.seed.filter(|s| *s > MAX_SEED) {
            return Err(invalid(
                "seed",
                format!("`seed` must be at most {MAX_SEED}, got {seed}"),
            ));
        }

        for (i, block) in self.blocks.iter().enumerate() {
            self.validate_block(i, block, rules)?;
        }

        for track in Track::ALL {
            let mut on_track: Vec<usize> = (0..self.blocks.len())
                .filter(|&i| self.blocks[i].track == track)
                .collect();
            on_track.sort_by_key(|&i| self.blocks[i].start_ms);
            for pair in on_track.windows(2) {
                let (a, b) = (&self.blocks[pair[0]], &self.blocks[pair[1]]);
                if b.start_ms < a.end_ms() {
                    let (first, second) = (pair[0].min(pair[1]), pair[0].max(pair[1]));
                    return Err(ScenarioError::Overlap {
                        scenario: id.clone(),
                        track,
                        first: first + 1,
                        second: second + 1,
                    });
                }
            }
        }

        if let Some(length) = self.length_ms {
            let end = self.end_ms();
            if length == 0 || length > MAX_SCENARIO_MS {
                return Err(invalid(
                    "length_ms",
                    format!("`length_ms` must be within 1..={MAX_SCENARIO_MS}, got {length}"),
                ));
            }
            if length < end {
                return Err(invalid(
                    "length_ms",
                    format!("`length_ms` is {length}, but the last block ends at {end}"),
                ));
            }
        }
        Ok(())
    }

    fn validate_block(
        &self,
        index: usize,
        block: &BlockConfig,
        rules: &RuleSet,
    ) -> Result<(), ScenarioError> {
        let fail = |field: Option<&'static str>, reason: String| ScenarioError::Block {
            scenario: self.id.clone(),
            block: index + 1,
            field,
            reason,
        };
        if let Some(name) = &block.name {
            check_name(name).map_err(|reason| fail(Some("name"), reason))?;
        }
        if block.start_ms > MAX_SCENARIO_MS {
            return Err(fail(
                Some("start_ms"),
                format!(
                    "`start_ms` must be at most {MAX_SCENARIO_MS}, got {}",
                    block.start_ms
                ),
            ));
        }
        if block.duration_ms == 0 || block.duration_ms > MAX_SCENARIO_MS {
            return Err(fail(
                Some("duration_ms"),
                format!(
                    "`duration_ms` must be within 1..={MAX_SCENARIO_MS}, got {}",
                    block.duration_ms
                ),
            ));
        }
        if block.end_ms() > MAX_SCENARIO_MS {
            return Err(fail(
                Some("duration_ms"),
                format!(
                    "the block ends at {}, past the {MAX_SCENARIO_MS} ms limit",
                    block.end_ms()
                ),
            ));
        }
        match &block.action {
            BlockAction::Rules { rules: ids } => {
                if ids.is_empty() {
                    return Err(fail(
                        Some("rules"),
                        "`rules` must list at least one rule".to_owned(),
                    ));
                }
                let mut listed = HashSet::with_capacity(ids.len());
                for rule in ids {
                    if !listed.insert(rule.as_str()) {
                        return Err(fail(Some("rules"), format!("`rules` lists `{rule}` twice")));
                    }
                    if !rules.contains(rule) {
                        return Err(ScenarioError::MissingRule {
                            scenario: self.id.clone(),
                            block: index + 1,
                            rule: rule.clone(),
                        });
                    }
                }
            }
            BlockAction::Inline(disturbance) => {
                let id = block_rule_id(&self.id, index);
                Rule::compile_unchecked(&disturbance.to_rule(id.clone()))
                    .map_err(|e| fail(e.field(), strip_rule_prefix(&e.to_string(), &id)))?;
            }
        }
        Ok(())
    }

    /// Compiles the blocks at `active` into rules for the engine, each with
    /// where it came from. A Rack rule referenced by two active blocks is
    /// taken once, from the first.
    pub(crate) fn compile(
        &self,
        active: &[usize],
        rules: &RuleSet,
    ) -> Vec<(Rule, Arc<ScenarioSource>)> {
        let mut out: Vec<(Rule, Arc<ScenarioSource>)> = Vec::new();
        for &index in active {
            let Some(block) = self.blocks.get(index) else {
                continue;
            };
            let source = Arc::new(ScenarioSource {
                scenario: self.id.clone(),
                block: u32::try_from(index).unwrap_or(u32::MAX),
                track: block.track,
                name: block.name.clone(),
            });
            match &block.action {
                BlockAction::Rules { rules: ids } => {
                    for id in ids {
                        if out.iter().any(|(r, _)| &**r.id() == id) {
                            continue;
                        }
                        // The store refuses edits that leave a reference dangling,
                        // so a missing rule only means the two raced; the block
                        // then plays without it.
                        let Some(config) = rules.configs().iter().find(|c| &c.id == id) else {
                            continue;
                        };
                        let config = RuleConfig {
                            enabled: true,
                            ..config.clone()
                        };
                        if let Ok(rule) = Rule::compile(&config) {
                            out.push((rule, Arc::clone(&source)));
                        }
                    }
                }
                BlockAction::Inline(disturbance) => {
                    let config = disturbance.to_rule(block_rule_id(&self.id, index));
                    if let Ok(rule) = Rule::compile_unchecked(&config) {
                        out.push((rule, Arc::clone(&source)));
                    }
                }
            }
        }
        out
    }
}

/// The rule id a block's own disturbance fires under: `scenario/n`, with `n`
/// counted from 1. A `/` never appears in a Rack rule id.
#[must_use]
pub fn block_rule_id(scenario: &str, index: usize) -> String {
    format!("{scenario}/{}", index + 1)
}

fn strip_rule_prefix(message: &str, id: &str) -> String {
    let prefix = format!("rule `{id}`: ");
    message.strip_prefix(&prefix).unwrap_or(message).to_owned()
}

/// Characters that don't show, or turn the text after them around. The two
/// joiners (U+200C, U+200D) are not among them: emoji and some scripts need
/// them between letters.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
    )
}

fn check_name(name: &str) -> Result<(), String> {
    let blank = |c: char| c.is_whitespace() || matches!(c, '\u{200c}' | '\u{200d}');
    if name.chars().all(blank) {
        return Err("`name` must not be blank".to_owned());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "`name` must be at most {MAX_NAME_CHARS} characters"
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("`name` must not contain control characters".to_owned());
    }
    if let Some(c) = name.chars().find(|&c| is_invisible(c)) {
        return Err(format!(
            "`name` must not contain invisible characters (U+{:04X})",
            u32::from(c)
        ));
    }
    Ok(())
}

/// Checks user scenarios: each one on its own, unique ids, and no id that
/// belongs to the presets.
pub fn validate_all(scenarios: &[ScenarioConfig], rules: &RuleSet) -> Result<(), ScenarioError> {
    let mut ids = HashSet::with_capacity(scenarios.len());
    for scenario in scenarios {
        scenario.validate(rules)?;
        if scenario.is_preset() {
            return Err(ScenarioError::ReservedId(scenario.id.clone()));
        }
        if !ids.insert(scenario.id.as_str()) {
            return Err(ScenarioError::DuplicateId(scenario.id.clone()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
