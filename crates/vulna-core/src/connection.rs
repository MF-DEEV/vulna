//! What the server does with a connection instead of answering, for modules
//! that break the connection itself.
//!
//! A layer puts a [`ConnectionFate`] in the response extensions; the server
//! (in `vulna-proxy`) acts on it instead of writing the response. Everything
//! else about the transport stays generic.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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

/// Where a connection was when the network went offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    /// Just opened; it had not sent anything.
    New,
    /// Already open, idle or in the middle of requests.
    Open,
}

/// Set by the server, in each request's extensions, once an Offline rule has
/// reset the request's connection, so requests still on it are not taken for
/// the app hanging up.
#[derive(Clone, Debug, Default)]
pub struct OfflineReset(Arc<AtomicBool>);

impl OfflineReset {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
