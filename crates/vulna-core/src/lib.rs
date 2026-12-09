//! Rule engine, disturbance modules and shared types.
//!
//! A request flows through [`pipeline`]: the engine decides once which rules fire
//! ([`Decision`]), every disturbance layer reads that decision from the request
//! extensions and applies its own effect, and the observer turns the outcome into a
//! [`RequestEvent`].
//!
//! While body capture is on, the decision also carries the capture limit: the
//! observer creates an [`Exchange`] for the request and fills in what the app sent
//! and received, and a layer right above the transport records what the upstream
//! sent. Every response body is followed to its end, so a body that breaks off is
//! reported through [`EventSink::finish`].
//!
//! A module that acts on the response (delay, status, body, throttling, cutting the
//! stream) is a [`Module`] variant, an [`Effect`] and a layer added in [`pipeline`];
//! the transport in `vulna-proxy` does not change. A module that has to close
//! or hold the connection instead of answering leaves a [`ConnectionFate`] in
//! the response, and the server acts on it. Offline goes further: while a rule
//! takes the whole network down ([`Engine::watch_offline`]), the server resets
//! connections itself and records a [`RequestEvent`] for each one.
//!
//! A [`Player`] plays a [`ScenarioConfig`]: it follows the playhead and gives
//! the engine the rules of the blocks under it, which the engine evaluates
//! ahead of the Rack's rules.

pub mod bandwidth;
pub mod body;
pub mod capture;
pub mod codec;
pub mod config;
pub mod connection;
pub mod engine;
pub mod event;
pub mod headers;
pub mod json;
pub mod layer;
pub mod mutate;
pub mod rule;
pub mod scenario;

pub use body::{BoxError, ProxyBody};
pub use capture::{
    CaptureSettings, CaptureUsage, CapturedBody, CapturedExchange, CapturedHeader, CapturedMessage,
    Exchange,
};
pub use config::{
    CaptureConfig, Config, ConfigError, DeviceConfig, FrontendConfig, PanelConfig, ProxyConfig,
    UpstreamConfig,
};
pub use connection::{ConnectionFate, ConnectionState, OfflineReset};
pub use engine::{Applied, Decision, Effect, Engine};
pub use event::{
    AppliedModule, BodyOutcome, BodyState, EventSink, NoopSink, RequestEvent, Tee, UpstreamOutcome,
};
pub use layer::{Pipeline, pipeline};
pub use mutate::{Mutation, MutationChange, MutationPreview, MutationReport};
pub use rule::{
    DropMode, HeaderMatch, Module, ModuleKind, Network, NetworkProfile, Percent, Rule, RuleConfig,
    RuleError, RuleSet,
};
pub use scenario::{
    BlockAction, BlockConfig, Disturbance, Playback, PlaybackState, Player, PlayerError,
    ScenarioConfig, ScenarioError, ScenarioSource, Track,
};
