//! One Chrome, several CDP clients, each with its own tabs.
//!
//! Chrome locks its profile folder, so only one program can open it. A keeper holds the one Chrome per profile on
//! `--remote-debugging-pipe` (no TCP port) and every run attaches to the keeper. This crate is the part in the middle:
//! [`Mux`] takes Chrome's pipe and any number of client connections and makes each client believe it has a browser of
//! its own, with the profile's logins.
//!
//! Access is an allow-list kept here, never left to the clients: a client sees and touches the tabs it created and the
//! popups of those, on every session it has (`policy`, `tabs`). Who may connect at all is the caller's decision.
//!
//! - `framing`: the client wire and Chrome's NUL-delimited JSON.
//! - `tabs`: who owns which tab, and `may_close`.
//! - `policy`: which methods a session may send.
//! - `mux`: the shared state and threads; `commands` routes what clients say, `events` what Chrome says.
//! - `downloads`: one download folder per client. `outbox`: the bounded queue to each client.

mod commands;
mod downloads;
mod events;
pub mod framing;
mod message;
mod mux;
mod outbox;
mod policy;
pub mod tabs;

pub use mux::{ClientInfo, Config, Mux};
pub use outbox::Gone;
pub use tabs::{ClientId, Owner, Tab, TabId, may_close};

#[cfg(test)]
mod tests;
