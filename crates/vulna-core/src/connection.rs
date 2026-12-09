//! What the server does with a connection instead of answering, for modules
//! that break the connection itself.
//!
//! A layer puts a [`ConnectionFate`] in the response extensions; the server
//! (in `vulna-proxy`) acts on it instead of writing the response. Offline also
//! reaches past single requests: the server resets whole connections while
//! the network is down, and marks them with an [`OfflineReset`] so requests
//! still on them are reported as cut off by Offline.

use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::event::AppliedModule;

/// Replaces sending a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionFate {
    /// Close the connection without writing anything.
    Close,
    /// Close the whole connection with a TCP reset, as a network that went
    /// away would.
    Reset,
    /// Keep the connection open and never write anything.
    Hang,
}

/// Where a connection was when an Offline rule reset it as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ConnectionState {
    /// Just opened; no request had come through.
    New,
    /// Already open, idle or in the middle of requests.
    Open,
}

/// Shared by every request on one connection, in their extensions. Once an
/// Offline rule resets the connection it holds that rule, so the requests
/// still on it are reported as cut off by it rather than as the app hanging
/// up, and the server closes the socket with a TCP reset.
#[derive(Clone, Debug, Default)]
pub struct OfflineReset(Arc<OnceLock<AppliedModule>>);

impl OfflineReset {
    /// Marks the connection as reset by `rule`. The first rule sticks.
    pub fn set(&self, rule: AppliedModule) {
        let _ = self.0.set(rule);
    }

    #[must_use]
    pub fn rule(&self) -> Option<&AppliedModule> {
        self.0.get()
    }

    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.get().is_some()
    }
}
