//! What the server does with a connection instead of answering, for modules
//! that break the connection itself.
//!
//! A layer puts a [`ConnectionFate`] in the response extensions; the server
//! (in `vulna-proxy`) acts on it instead of writing the response. Everything
//! else about the transport stays generic.

/// Replaces sending a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionFate {
    /// Close the connection without writing anything.
    Close,
    /// Keep the connection open and never write anything.
    Hang,
}
