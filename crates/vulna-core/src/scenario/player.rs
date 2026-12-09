//! Plays a scenario: follows the playhead and keeps the engine's scenario
//! rules equal to the blocks under it.

use std::{
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rand::{SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};
use tokio::{sync::Notify, time::Instant};
use ts_rs::TS;

use super::ScenarioConfig;
use crate::engine::{DynRng, Engine, ScenarioRules};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    /// Held at `position_ms`, with the blocks there still on.
    Paused,
}

/// Where the player is. Sent whenever it starts, stops, pauses, moves or
/// crosses a block boundary; in between, a client moves the playhead on by
/// itself from `position_ms` and `at_ms`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Playback {
    pub state: PlaybackState,
    /// The loaded scenario's id; `null` when stopped.
    pub scenario: Option<String>,
    /// The playhead within the current pass.
    pub position_ms: u64,
    pub length_ms: u64,
    #[serde(rename = "loop")]
    pub looping: bool,
    /// Passes completed since the scenario started, when it loops.
    pub iteration: u64,
    /// Indices (from 0) of the blocks under the playhead, in precedence order.
    pub active: Vec<u32>,
    /// Unix time in milliseconds at which `position_ms` was read.
    pub at_ms: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlayerError {
    #[error("no scenario is playing")]
    NotLoaded,
    #[error("scenario `{0}` has nothing to play; add a block or set `length_ms`")]
    Empty(String),
    #[error("position {at_ms} ms is past the end of the scenario ({length_ms} ms)")]
    OutOfRange { at_ms: u64, length_ms: u64 },
}

/// Plays one scenario at a time against an [`Engine`].
///
/// Commands take effect before they return. [`Player::run`] has to be
/// running for the playhead to cross block boundaries on its own.
pub struct Player {
    engine: Arc<Engine>,
    inner: Mutex<Inner>,
    wake: Notify,
    notify: Box<dyn Fn(&Playback) + Send + Sync>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("playback", &self.playback())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Stopped,
    /// The playhead is `offset` ms plus the time since `origin`.
    Playing {
        origin: Instant,
        offset: u64,
    },
    Paused {
        position: u64,
    },
}

struct Inner {
    mode: Mode,
    scenario: Option<Arc<ScenarioConfig>>,
    looping: bool,
    iteration: u64,
    /// The pass and the blocks the engine holds right now.
    installed: Option<(u64, Vec<usize>)>,
    /// Restart the scenario's dice at the next install.
    reseed: bool,
    /// The dice the installed blocks roll, shared with the engine.
    rng: Option<Arc<Mutex<DynRng>>>,
}

impl Player {
    /// `notify` hears every change, in order, while the player's lock is held;
    /// it must not block or call back into the player.
    pub fn new(
        engine: Arc<Engine>,
        notify: impl Fn(&Playback) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            engine,
            inner: Mutex::new(Inner {
                mode: Mode::Stopped,
                scenario: None,
                looping: false,
                iteration: 0,
                installed: None,
                reseed: false,
                rng: None,
            }),
            wake: Notify::new(),
            notify: Box::new(notify),
        })
    }

    /// Moves the playhead across block boundaries until `shutdown` resolves.
    pub async fn run(self: Arc<Self>, shutdown: impl Future<Output = ()>) {
        let mut shutdown = std::pin::pin!(shutdown);
        loop {
            let deadline = {
                let mut inner = self.lock();
                let now = Instant::now();
                if self.sync(&mut inner, now, false) {
                    self.publish(&inner, now);
                }
                next_deadline(&inner, now)
            };
            let sleep = async {
                match deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = &mut shutdown => break,
                () = self.wake.notified() => {}
                () = sleep => {}
            }
        }
    }

    #[must_use]
    pub fn playback(&self) -> Playback {
        let mut inner = self.lock();
        let now = Instant::now();
        if self.sync(&mut inner, now, false) {
            self.publish(&inner, now);
        }
        snapshot(&inner, now)
    }

    /// Loads `scenario` and plays it from `at_ms` (the start by default),
    /// replacing whatever was playing. `looping` overrides the scenario's
    /// `loop` for this run.
    pub fn start(
        &self,
        scenario: ScenarioConfig,
        at_ms: Option<u64>,
        looping: Option<bool>,
    ) -> Result<Playback, PlayerError> {
        let length_ms = scenario.length_ms();
        if length_ms == 0 {
            return Err(PlayerError::Empty(scenario.id));
        }
        let at_ms = at_ms.unwrap_or(0);
        if at_ms >= length_ms {
            return Err(PlayerError::OutOfRange { at_ms, length_ms });
        }
        Ok(self.command(|inner, now| {
            inner.looping = looping.unwrap_or(scenario.looping);
            inner.scenario = Some(Arc::new(scenario));
            inner.iteration = 0;
            inner.mode = Mode::Playing {
                origin: now,
                offset: at_ms,
            };
            inner.reseed = true;
            true
        }))
    }

    /// Holds the playhead where it is. The blocks under it stay on.
    pub fn pause(&self) -> Result<Playback, PlayerError> {
        self.try_command(|inner, now| {
            if let Mode::Playing { .. } = inner.mode {
                inner.mode = Mode::Paused {
                    position: position(inner.mode, now),
                };
            }
            Ok(false)
        })
    }

    pub fn resume(&self) -> Result<Playback, PlayerError> {
        self.try_command(|inner, now| {
            if let Mode::Paused { position } = inner.mode {
                inner.mode = Mode::Playing {
                    origin: now,
                    offset: position,
                };
            }
            Ok(false)
        })
    }

    pub fn stop(&self) -> Playback {
        self.command(|inner, _| {
            inner.mode = Mode::Stopped;
            inner.scenario = None;
            inner.iteration = 0;
            false
        })
    }

    /// Moves the playhead within the current pass. The scenario's dice start
    /// over, as they do at the start of every pass.
    pub fn seek(&self, at_ms: u64) -> Result<Playback, PlayerError> {
        self.try_command(|inner, now| {
            let length_ms = inner.scenario.as_ref().map_or(0, |s| s.length_ms());
            if at_ms >= length_ms {
                return Err(PlayerError::OutOfRange { at_ms, length_ms });
            }
            inner.mode = match inner.mode {
                Mode::Playing { .. } => Mode::Playing {
                    origin: now,
                    offset: at_ms,
                },
                _ => Mode::Paused { position: at_ms },
            };
            inner.reseed = true;
            Ok(false)
        })
    }

    /// Turns looping on or off for this run.
    pub fn set_loop(&self, looping: bool) -> Result<Playback, PlayerError> {
        self.try_command(|inner, _| {
            inner.looping = looping;
            Ok(false)
        })
    }

    /// Follows edits: `scenarios` are the user's scenarios now, and the Rack's
    /// rules may have changed too. `renamed` is an `(old, new)` id pair when
    /// the edit renamed a scenario. A deleted scenario stops; an edited or
    /// renamed one keeps its playhead, wrapping or stopping if it got shorter.
    pub fn refresh(
        &self,
        scenarios: &[ScenarioConfig],
        renamed: Option<(&str, &str)>,
        rules_changed: bool,
    ) {
        // Nothing to follow, and nothing to announce.
        {
            let inner = self.lock();
            let Some(current) = &inner.scenario else {
                return;
            };
            let unchanged = current.is_preset()
                || (renamed.is_none_or(|(old, _)| old != current.id)
                    && scenarios.iter().any(|s| s == &**current));
            if unchanged && !rules_changed {
                return;
            }
        }
        self.command(|inner, _| {
            let Some(current) = inner.scenario.clone() else {
                return false;
            };
            if current.is_preset() {
                return true;
            }
            let id = match renamed {
                Some((old, new)) if old == current.id => new,
                _ => current.id.as_str(),
            };
            match scenarios.iter().find(|s| s.id == id) {
                Some(edited) if edited.length_ms() > 0 => {
                    if *edited != *current {
                        if edited.looping != current.looping {
                            inner.looping = edited.looping;
                        }
                        inner.scenario = Some(Arc::new(edited.clone()));
                    }
                }
                _ => {
                    inner.mode = Mode::Stopped;
                    inner.scenario = None;
                    inner.iteration = 0;
                }
            }
            true
        });
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `edit`, brings the engine in line (rebuilding the scenario's rules
    /// when `edit` returns true) and tells everyone.
    fn command(&self, edit: impl FnOnce(&mut Inner, Instant) -> bool) -> Playback {
        let Ok(playback) = self
            .try_command_inner(|inner, now| Ok::<_, std::convert::Infallible>(edit(inner, now)));
        playback
    }

    /// [`Player::command`] for commands that need a loaded scenario. Nothing
    /// changes when `edit` fails.
    fn try_command(
        &self,
        edit: impl FnOnce(&mut Inner, Instant) -> Result<bool, PlayerError>,
    ) -> Result<Playback, PlayerError> {
        self.try_command_inner(|inner, now| {
            if inner.scenario.is_none() {
                return Err(PlayerError::NotLoaded);
            }
            edit(inner, now)
        })
    }

    fn try_command_inner<E>(
        &self,
        edit: impl FnOnce(&mut Inner, Instant) -> Result<bool, E>,
    ) -> Result<Playback, E> {
        let mut inner = self.lock();
        let now = Instant::now();
        // The playhead may have crossed a boundary the driver has not seen yet.
        if self.sync(&mut inner, now, false) {
            self.publish(&inner, now);
        }
        let force = edit(&mut inner, now)?;
        self.sync(&mut inner, now, force);
        let playback = snapshot(&inner, now);
        (self.notify)(&playback);
        drop(inner);
        self.wake.notify_one();
        Ok(playback)
    }

    fn publish(&self, inner: &Inner, now: Instant) {
        (self.notify)(&snapshot(inner, now));
    }

    /// Wraps or ends the pass when the playhead is past it, and gives the
    /// engine the blocks under the playhead if they changed (or if `force`).
    /// Returns whether anything changed.
    fn sync(&self, inner: &mut Inner, now: Instant, force: bool) -> bool {
        let Some(scenario) = inner.scenario.clone() else {
            inner.mode = Mode::Stopped;
            if inner.installed.take().is_some() {
                self.engine.set_scenario(None);
                return true;
            }
            return false;
        };
        let length = scenario.length_ms();
        let mut pos = position(inner.mode, now);
        if pos >= length {
            if !inner.looping || length == 0 {
                inner.mode = Mode::Stopped;
                inner.scenario = None;
                inner.iteration = 0;
                inner.installed = None;
                self.engine.set_scenario(None);
                return true;
            }
            let laps = pos / length;
            inner.iteration = inner.iteration.saturating_add(laps);
            pos %= length;
            match &mut inner.mode {
                Mode::Playing { origin, offset } => {
                    let back = laps.saturating_mul(length);
                    if *offset >= back {
                        *offset -= back;
                    } else {
                        *origin += Duration::from_millis(back - *offset);
                        *offset = 0;
                    }
                }
                Mode::Paused { position } => *position = pos,
                Mode::Stopped => {}
            }
        }

        let active = scenario.active_at(pos);
        let new_pass = inner
            .installed
            .as_ref()
            .is_none_or(|(iteration, _)| *iteration != inner.iteration);
        let reseed = inner.reseed || new_pass;
        let moved = inner.installed.as_ref().map(|(_, a)| a) != Some(&active);
        if !(force || reseed || moved) {
            return false;
        }
        let rng = match (&inner.rng, reseed) {
            (Some(rng), false) => Arc::clone(rng),
            _ => Arc::new(Mutex::new(self.rng_for(&scenario, inner.iteration))),
        };
        inner.rng = Some(Arc::clone(&rng));
        let rules = scenario.compile(&active, &self.engine.rules());
        self.engine.set_scenario(Some(ScenarioRules { rules, rng }));
        inner.installed = Some((inner.iteration, active));
        inner.reseed = false;
        true
    }

    /// The scenario's dice for pass `iteration`: from its seed or the global
    /// one, so a pass rolls the same way each time it is played, or from the
    /// OS without either. The seed is mixed first, so the scenario's dice
    /// never run in step with the Rack's, which roll from the global seed.
    fn rng_for(&self, scenario: &ScenarioConfig, iteration: u64) -> DynRng {
        match scenario.seed.or(self.engine.seed()) {
            Some(seed) => Box::new(StdRng::seed_from_u64(mix(
                seed ^ mix(iteration.wrapping_add(1))
            ))),
            None => Box::new(rand::make_rng::<StdRng>()),
        }
    }
}

/// The `SplitMix64` finalizer: spreads nearby seeds far apart.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn position(mode: Mode, now: Instant) -> u64 {
    match mode {
        Mode::Stopped => 0,
        Mode::Playing { origin, offset } => offset.saturating_add(
            u64::try_from(now.saturating_duration_since(origin).as_millis()).unwrap_or(u64::MAX),
        ),
        Mode::Paused { position } => position,
    }
}

/// When the playhead next crosses a block boundary or the end of the pass.
fn next_deadline(inner: &Inner, now: Instant) -> Option<Instant> {
    let Mode::Playing { origin, offset } = inner.mode else {
        return None;
    };
    let scenario = inner.scenario.as_ref()?;
    let next = scenario.next_change_after(position(inner.mode, now))?;
    Some(origin + Duration::from_millis(next.saturating_sub(offset)))
}

fn snapshot(inner: &Inner, now: Instant) -> Playback {
    let at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let Some(scenario) = &inner.scenario else {
        return Playback {
            at_ms,
            ..Playback::default()
        };
    };
    Playback {
        state: match inner.mode {
            Mode::Stopped => PlaybackState::Stopped,
            Mode::Playing { .. } => PlaybackState::Playing,
            Mode::Paused { .. } => PlaybackState::Paused,
        },
        scenario: Some(scenario.id.clone()),
        position_ms: position(inner.mode, now).min(scenario.length_ms()),
        length_ms: scenario.length_ms(),
        looping: inner.looping,
        iteration: inner.iteration,
        active: inner
            .installed
            .as_ref()
            .map(|(_, active)| {
                active
                    .iter()
                    .map(|&i| u32::try_from(i).unwrap_or(u32::MAX))
                    .collect()
            })
            .unwrap_or_default(),
        at_ms,
    }
}
