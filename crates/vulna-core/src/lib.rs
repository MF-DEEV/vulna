//! Rule engine, disturbance modules and shared types.
//!
//! A request flows through [`pipeline`]: the engine decides once which rules fire
//! ([`Decision`]), every disturbance layer reads that decision from the request
//! extensions and applies its own effect, and the observer turns the outcome into a
//! [`RequestEvent`]. Adding a module means adding a [`Module`] variant, an [`Effect`]
//! and a layer; the transport in `vulna-proxy` stays untouched.

pub mod body;
pub mod config;
pub mod engine;
pub mod event;
pub mod layer;
pub mod rule;

pub use body::{BoxError, ProxyBody};
pub use config::{Config, ConfigError, ProxyConfig, UpstreamConfig};
pub use engine::{Applied, Decision, Effect, Engine};
pub use event::{AppliedModule, EventSink, RequestEvent, UpstreamOutcome};
pub use layer::{Pipeline, pipeline};
pub use rule::{HeaderMatch, Module, ModuleKind, Percent, Rule, RuleConfig, RuleError, RuleSet};
