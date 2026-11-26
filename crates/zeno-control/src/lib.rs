//! # zeno-control
//!
//! Remote control: a dependency-free HTTP + WebSocket API (`127.0.0.1:4466` by default) for
//! Stream Deck, Bitfocus Companion, scoreboards and scripts. Requests are queued as
//! [`ControlCommand`]s that the studio executes; the studio publishes its real state back.

pub mod api;

pub use api::{compute_accept_key, encode_text_frame, ControlCommand, ControlServer, ControlState};
