use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use vulna_core::{
    BlockAction, BodyState, ModuleKind, Playback, PlaybackState, RequestEvent, ScenarioConfig,
    ScenarioSource,
};

use super::{
    BlockSpan, EndpointStats, MAX_ENDPOINTS, MAX_FAILURES, MAX_SLOWEST, MAX_TIMELINE, PlaySpan,
    REPORT_VERSION, RequestSummary, RuleStats, SessionReport, StatusCount, Totals,
    histogram::{Histogram, round},
};

/// Tallies events and playback into a [`SessionReport`].
///
/// A request is counted once its body ends, since only then is it known
/// whether the body broke off. Until then it waits on its own, and a report
/// made meanwhile counts it as it stands.
#[derive(Debug)]
pub struct Recorder {
    started_at_ms: u64,
    inner: Mutex<Tally>,
}

#[derive(Clone, Debug, Default)]
struct Tally {
    totals: Counts,
    bodies_cut: u64,
    bodies_abandoned: u64,
    mutated: u64,
    scenario_fired: u64,
    connections_reset: u64,
    injected_ms: f64,
    /// Requests whose body is still arriving, by event id.
    streaming: HashMap<u64, RequestEvent>,
    endpoints: HashMap<(String, String), Counts>,
    other: Counts,
    rules: HashMap<RuleKey, RuleCount>,
    slowest: BinaryHeap<Reverse<Slow>>,
    failures: Vec<RequestSummary>,
    plays: Vec<Play>,
    timeline: Vec<Span>,
    timeline_omitted: u64,
    /// Indices into `timeline` of the spans still open.
    open: Vec<usize>,
    /// Blocks on now whose span was left out of `timeline`: scenario, pass
    /// and block.
    open_omitted: Vec<(String, u64, u32)>,
}

#[derive(Clone, Debug, Default)]
struct Counts {
    requests: u64,
    disturbed: u64,
    failed: u64,
    no_response: u64,
    statuses: BTreeMap<u16, u64>,
    latency: Histogram,
}

type RuleKey = (String, ModuleKind, Option<(String, u32)>);

#[derive(Clone, Debug)]
struct RuleCount {
    source: Option<ScenarioSource>,
    fired: u64,
    failed: u64,
}

#[derive(Clone, Debug)]
struct Play {
    scenario: String,
    start_at_ms: u64,
    end_at_ms: Option<u64>,
    passes: u64,
}

#[derive(Clone, Debug)]
struct Span {
    scenario: String,
    block: u32,
    pass: u64,
    start_at_ms: u64,
    end_at_ms: Option<u64>,
    fired: u64,
}

/// A request among the slowest, ordered by duration and then by `seq`, the
/// earlier one first.
#[derive(Clone, Debug)]
struct Slow {
    micros: u64,
    summary: RequestSummary,
}

impl PartialEq for Slow {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Slow {}

impl PartialOrd for Slow {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Slow {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.micros
            .cmp(&other.micros)
            .then_with(|| other.summary.seq.cmp(&self.summary.seq))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    /// Starts the session now.
    #[must_use]
    pub fn new() -> Self {
        Self::starting_at(now_ms())
    }

    /// Starts the session at Unix time `started_at_ms`.
    #[must_use]
    pub fn starting_at(started_at_ms: u64) -> Self {
        Self {
            started_at_ms,
            inner: Mutex::default(),
        }
    }

    #[must_use]
    pub fn started_at_ms(&self) -> u64 {
        self.started_at_ms
    }

    fn lock(&self) -> MutexGuard<'_, Tally> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An event as the event log records it, with its `seq`.
    pub fn record(&self, event: &RequestEvent) {
        let mut tally = self.lock();
        if event.connection.is_some() {
            tally.connections_reset += 1;
            tally.scenario_fired += u64::from(event.applied.iter().any(|a| a.scenario.is_some()));
            tally.fire(event, true);
        } else if event
            .body
            .as_ref()
            .is_some_and(|b| b.state == BodyState::Streaming)
        {
            tally.streaming.insert(event.id, event.clone());
        } else {
            tally.count(event, self.started_at_ms);
        }
    }

    /// The end of a recorded event's body, with its final list of fired rules.
    pub fn finish(&self, event: &RequestEvent) {
        let mut tally = self.lock();
        let Some(mut recorded) = tally.streaming.remove(&event.id) else {
            return;
        };
        recorded.body.clone_from(&event.body);
        recorded.applied.clone_from(&event.applied);
        tally.count(&recorded, self.started_at_ms);
    }

    /// Follows the player, for the timeline.
    pub fn playback(&self, playback: &Playback) {
        self.lock().playback(playback);
    }

    /// The report as of now. `scenario` looks up a scenario by id, for the
    /// names and contents of its blocks.
    #[must_use]
    pub fn report(
        &self,
        run_id: u64,
        seed: Option<u64>,
        scenario: impl Fn(&str) -> Option<ScenarioConfig>,
    ) -> SessionReport {
        let mut tally = self.lock().clone();
        let ended_at_ms = now_ms().max(self.started_at_ms);
        let streaming = std::mem::take(&mut tally.streaming);
        let in_flight = streaming.len() as u64;
        let mut streaming: Vec<_> = streaming.into_values().collect();
        streaming.sort_by_key(|e| e.seq);
        for event in &streaming {
            tally.count(event, self.started_at_ms);
        }
        tally.into_report(
            Session {
                started_at_ms: self.started_at_ms,
                ended_at_ms,
                run_id,
                seed,
                in_flight,
            },
            &scenario,
        )
    }
}

/// The request is one the app didn't get a whole, good answer to.
fn is_failed(event: &RequestEvent) -> bool {
    let injected = || {
        event
            .applied
            .iter()
            .any(|a| matches!(a.module, ModuleKind::Error | ModuleKind::Timeout))
    };
    match event.status {
        None => true,
        Some(status) if status >= 500 => true,
        Some(status) if status >= 400 && injected() => true,
        Some(_) => event
            .body
            .as_ref()
            .is_some_and(|b| b.state == BodyState::Failed),
    }
}

/// `/users/42?x=1` becomes `/users/:id`: numbers, UUIDs and long hex strings
/// stand for ids.
pub(super) fn route(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut out = String::with_capacity(path.len());
    for (i, segment) in path.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        if is_id(segment) {
            out.push_str(":id");
        } else {
            out.push_str(segment);
        }
    }
    out
}

fn is_id(segment: &str) -> bool {
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    let uuid = segment.len() == 36
        && segment.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && hex(&segment.replace('-', ""));
    (!segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit()))
        || uuid
        || (segment.len() >= 16 && hex(segment))
}

fn path_only(path: &str) -> String {
    path.split(['?', '#']).next().unwrap_or_default().to_owned()
}

fn duration_ms(event: &RequestEvent) -> f64 {
    event.total_ms + event.body.as_ref().map_or(0.0, |b| b.ms)
}

impl Counts {
    fn add(&mut self, event: &RequestEvent, failed: bool, ms: f64) {
        self.requests += 1;
        self.disturbed += u64::from(event.is_disturbed());
        self.failed += u64::from(failed);
        match event.status {
            Some(status) => *self.statuses.entry(status).or_default() += 1,
            None => self.no_response += 1,
        }
        self.latency.add(ms);
    }

    fn statuses(&self) -> Vec<StatusCount> {
        self.statuses
            .iter()
            .map(|(&status, &count)| StatusCount { status, count })
            .collect()
    }
}

impl Tally {
    fn count(&mut self, event: &RequestEvent, started_at_ms: u64) {
        let failed = is_failed(event);
        let ms = duration_ms(event);
        self.totals.add(event, failed, ms);
        self.injected_ms += event.injected_ms;
        match event.body.as_ref().map(|b| b.state) {
            Some(BodyState::Failed) => self.bodies_cut += 1,
            Some(BodyState::Abandoned) => self.bodies_abandoned += 1,
            _ => {}
        }
        self.mutated += u64::from(event.applied.iter().any(|a| a.module == ModuleKind::Mutate));
        self.scenario_fired += u64::from(event.applied.iter().any(|a| a.scenario.is_some()));

        let key = (event.method.clone(), route(&event.path));
        if let Some(counts) = self.endpoints.get_mut(&key) {
            counts.add(event, failed, ms);
        } else if self.endpoints.len() < MAX_ENDPOINTS {
            self.endpoints
                .entry(key)
                .or_default()
                .add(event, failed, ms);
        } else {
            self.other.add(event, failed, ms);
        }
        self.fire(event, failed);

        let summary = || summarize(event, started_at_ms, ms);
        if failed && self.failures.len() < MAX_FAILURES {
            self.failures.push(summary());
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "durations are finite and far below u64::MAX microseconds"
        )]
        let micros = (ms.max(0.0) * 1000.0) as u64;
        let slower = self
            .slowest
            .peek()
            .is_none_or(|Reverse(fastest)| micros > fastest.micros);
        if self.slowest.len() < MAX_SLOWEST || slower {
            self.slowest.push(Reverse(Slow {
                micros,
                summary: summary(),
            }));
            if self.slowest.len() > MAX_SLOWEST {
                self.slowest.pop();
            }
        }
    }

    /// Counts the rules that fired on `event`, and the blocks they came from.
    fn fire(&mut self, event: &RequestEvent, failed: bool) {
        for applied in &event.applied {
            let source = applied.scenario.as_ref();
            let key = (
                applied.rule_id.clone(),
                applied.module,
                source.map(|s| (s.scenario.clone(), s.block)),
            );
            let count = self.rules.entry(key).or_insert_with(|| RuleCount {
                source: source.cloned(),
                fired: 0,
                failed: 0,
            });
            count.fired += 1;
            count.failed += u64::from(failed);
            if let Some(source) = source
                && let Some(span) = self.span_of(source, event.started_at_ms)
            {
                span.fired += 1;
            }
        }
    }

    /// The span of `source` the request that started at `at` fell in: the
    /// one that was on then, else (for an Offline rule that cut the request
    /// off later) the one on now.
    fn span_of(&mut self, source: &ScenarioSource, at: u64) -> Option<&mut Span> {
        let same = |s: &Span| s.scenario == source.scenario && s.block == source.block;
        let during = self.timeline.iter().rposition(|s| {
            same(s) && s.start_at_ms <= at && s.end_at_ms.is_none_or(|end| at <= end)
        });
        let index = during.or_else(|| {
            self.open
                .iter()
                .copied()
                .rev()
                .find(|&i| same(&self.timeline[i]))
        })?;
        self.timeline.get_mut(index)
    }

    fn playback(&mut self, playback: &Playback) {
        let at = playback.at_ms;
        let playing = match (&playback.scenario, playback.state) {
            (Some(id), PlaybackState::Playing | PlaybackState::Paused) => Some(id.as_str()),
            _ => None,
        };

        let current = self.plays.last_mut().filter(|p| p.end_at_ms.is_none());
        match (current, playing) {
            // A restart sets the pass back to 0, and makes a play of its own.
            (Some(play), Some(id)) if play.scenario == id && playback.iteration >= play.passes => {
                play.passes = playback.iteration;
            }
            (current, playing) => {
                if let Some(play) = current {
                    play.end_at_ms = Some(at);
                }
                if let Some(id) = playing {
                    self.plays.push(Play {
                        scenario: id.to_owned(),
                        start_at_ms: at,
                        end_at_ms: None,
                        passes: playback.iteration,
                    });
                }
            }
        }

        let on = |span: &Span| {
            playing == Some(span.scenario.as_str())
                && span.pass == playback.iteration
                && playback.active.contains(&span.block)
        };
        let timeline = &mut self.timeline;
        self.open.retain(|&i| {
            let span = &mut timeline[i];
            let keep = on(span);
            if !keep {
                span.end_at_ms = Some(at);
            }
            keep
        });
        self.open_omitted.retain(|(scenario, pass, block)| {
            playing == Some(scenario.as_str())
                && *pass == playback.iteration
                && playback.active.contains(block)
        });
        let Some(id) = playing else {
            return;
        };
        for &block in &playback.active {
            if self.open.iter().any(|&i| self.timeline[i].block == block)
                || self
                    .open_omitted
                    .iter()
                    .any(|(_, pass, b)| *pass == playback.iteration && *b == block)
            {
                continue;
            }
            if self.timeline.len() >= MAX_TIMELINE {
                self.timeline_omitted += 1;
                self.open_omitted
                    .push((id.to_owned(), playback.iteration, block));
                continue;
            }
            self.open.push(self.timeline.len());
            self.timeline.push(Span {
                scenario: id.to_owned(),
                block,
                pass: playback.iteration,
                start_at_ms: at,
                end_at_ms: None,
                fired: 0,
            });
        }
    }

    fn into_report(
        self,
        session: Session,
        scenario: &dyn Fn(&str) -> Option<ScenarioConfig>,
    ) -> SessionReport {
        let endpoints = self.endpoint_stats();
        let rules = self.rule_stats();
        let (plays, timeline) = self.scenarios(session.started_at_ms, scenario);
        SessionReport {
            report_version: REPORT_VERSION,
            vulna_version: env!("CARGO_PKG_VERSION").to_owned(),
            run_id: session.run_id,
            started_at_ms: session.started_at_ms,
            ended_at_ms: session.ended_at_ms,
            seed: session.seed,
            totals: Totals {
                requests: self.totals.requests,
                disturbed: self.totals.disturbed,
                scenario_fired: self.scenario_fired,
                failed: self.totals.failed,
                no_response: self.totals.no_response,
                bodies_cut: self.bodies_cut,
                bodies_abandoned: self.bodies_abandoned,
                mutated: self.mutated,
                connections_reset: self.connections_reset,
                in_flight: session.in_flight,
                injected_ms: round(self.injected_ms),
                statuses: self.totals.statuses(),
                latency: self.totals.latency.latency(),
            },
            endpoints,
            rules,
            plays,
            timeline,
            timeline_omitted: self.timeline_omitted,
            slowest: self
                .slowest
                .into_sorted_vec()
                .into_iter()
                .map(|Reverse(slow)| slow.summary)
                .collect(),
            failures: self.failures,
            run: None,
        }
    }

    fn endpoint_stats(&self) -> Vec<EndpointStats> {
        let mut endpoints: Vec<EndpointStats> = self
            .endpoints
            .iter()
            .map(|((method, route), counts)| endpoint(method, route, counts))
            .collect();
        endpoints.sort_by(|a, b| {
            b.requests
                .cmp(&a.requests)
                .then_with(|| a.route.cmp(&b.route))
                .then_with(|| a.method.cmp(&b.method))
        });
        if self.other.requests > 0 {
            endpoints.push(endpoint("*", "(other)", &self.other));
        }
        endpoints
    }

    fn rule_stats(&self) -> Vec<RuleStats> {
        let mut rules: Vec<RuleStats> = self
            .rules
            .iter()
            .map(|((rule_id, module, _), count)| RuleStats {
                rule_id: rule_id.clone(),
                module: *module,
                scenario: count.source.clone(),
                fired: count.fired,
                failed: count.failed,
            })
            .collect();
        rules.sort_by(|a, b| {
            b.fired
                .cmp(&a.fired)
                .then_with(|| a.rule_id.cmp(&b.rule_id))
                .then_with(|| a.module.as_str().cmp(b.module.as_str()))
        });
        rules
    }

    /// The plays and the block spans, named after the scenarios as
    /// `scenario` finds them now.
    fn scenarios(
        &self,
        started_at_ms: u64,
        scenario: &dyn Fn(&str) -> Option<ScenarioConfig>,
    ) -> (Vec<PlaySpan>, Vec<BlockSpan>) {
        let since = |at: u64| at.saturating_sub(started_at_ms);
        let mut known: HashMap<&str, Option<ScenarioConfig>> = HashMap::new();
        for id in self
            .plays
            .iter()
            .map(|p| p.scenario.as_str())
            .chain(self.timeline.iter().map(|s| s.scenario.as_str()))
        {
            known.entry(id).or_insert_with(|| scenario(id));
        }
        let config = |id: &str| known.get(id).and_then(Option::as_ref);

        let plays = self
            .plays
            .iter()
            .map(|play| PlaySpan {
                name: config(&play.scenario).and_then(|s| s.name.clone()),
                scenario: play.scenario.clone(),
                start_ms: since(play.start_at_ms),
                end_ms: play.end_at_ms.map(since),
                passes: play.passes,
            })
            .collect();
        let timeline = self
            .timeline
            .iter()
            .map(|span| {
                let block = config(&span.scenario).and_then(|s| s.blocks.get(span.block as usize));
                let (module, rules) = match block.map(|b| &b.action) {
                    Some(BlockAction::Inline(d)) => (Some(d.module.kind()), Vec::new()),
                    Some(BlockAction::Rules { rules }) => (None, rules.clone()),
                    None => (None, Vec::new()),
                };
                BlockSpan {
                    scenario: span.scenario.clone(),
                    block: span.block,
                    pass: span.pass,
                    name: block.and_then(|b| b.name.clone()),
                    track: block.map(|b| b.track),
                    module,
                    rules,
                    start_ms: since(span.start_at_ms),
                    end_ms: span.end_at_ms.map(since),
                    fired: span.fired,
                }
            })
            .collect();
        (plays, timeline)
    }
}

/// What a report knows about the session besides the tally.
#[derive(Clone, Copy)]
struct Session {
    started_at_ms: u64,
    ended_at_ms: u64,
    run_id: u64,
    seed: Option<u64>,
    in_flight: u64,
}

fn endpoint(method: &str, route: &str, counts: &Counts) -> EndpointStats {
    EndpointStats {
        method: method.to_owned(),
        route: route.to_owned(),
        requests: counts.requests,
        disturbed: counts.disturbed,
        failed: counts.failed,
        no_response: counts.no_response,
        statuses: counts.statuses(),
        latency: counts.latency.latency(),
    }
}

fn summarize(event: &RequestEvent, started_at_ms: u64, ms: f64) -> RequestSummary {
    RequestSummary {
        seq: event.seq,
        at_ms: event.started_at_ms.saturating_sub(started_at_ms),
        method: event.method.clone(),
        path: path_only(&event.path),
        status: event.status,
        upstream_status: event.upstream_status,
        duration_ms: round(ms),
        injected_ms: round(event.injected_ms),
        body: event.body.as_ref().map(|b| b.state),
        applied: event.applied.clone(),
        error: event.error.clone(),
    }
}
