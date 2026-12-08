//! Rule engine, disturbance modules and shared types.
//!
//! A request flows through [`pipeline`]: the engine decides once which rules fire
//! ([`Decision`]), every disturbance layer reads that decision from the request
//! extensions and applies its own effect, and the observer turns the outcome into a
//! [`RequestEvent`].
//!
//! A module that acts on the response (delay, status, body, throttling, cutting the
//! stream) is a [`Module`] variant, an [`Effect`] and a layer added in [`pipeline`];
//! the transport in `vulna-proxy` does not change. Modules that act on the
//! connection itself, such as refusing connections (Offline) or resetting a socket
//! before any response, will need a hook in the transport.

pub mod body;
pub mod capture;
pub mod codec;
pub mod config;
pub mod engine;
pub mod event;
pub mod headers;
pub mod layer;
pub mod rule;

pub use body::{BoxError, ProxyBody};
pub use capture::{
    CaptureSettings, CaptureUsage, CapturedBody, CapturedExchange, CapturedHeader, CapturedMessage,
    Exchange,
};
pub use config::{CaptureConfig, Config, ConfigError, PanelConfig, ProxyConfig, UpstreamConfig};
pub use engine::{Applied, Decision, Effect, Engine};
pub use event::{
    AppliedModule, BodyOutcome, BodyState, EventSink, NoopSink, RequestEvent, Tee, UpstreamOutcome,
};
pub use layer::{Pipeline, pipeline};
pub use rule::{HeaderMatch, Module, ModuleKind, Percent, Rule, RuleConfig, RuleError, RuleSet};
