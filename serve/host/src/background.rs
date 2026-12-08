//! Background services started alongside the host API.

use crate::{
    agent::{backends, registry},
    channels,
    hub::Hub,
    market,
    remote::relay,
    screen, update, usage, voice,
};
use std::sync::Arc;

pub fn start(hub: &Arc<Hub>) {
    tokio::spawn(registry::refresh_loop());
    tokio::spawn(market::refresh_first_page());
    tokio::spawn(market::automatic_loop(hub.clone()));
    tokio::spawn(market::own_accounts::sweep_loop(hub.clone()));
    tokio::spawn(voice::refresh_loop(hub.clone()));
    tokio::spawn(backends::refresh_sign_in());
    tokio::spawn(usage::poll(hub.clone()));
    tokio::spawn(update::automatic_loop(hub.clone()));
    tokio::spawn(screen::serve_helpers(hub.screen.clone()));
    tokio::spawn(crate::chat::invite_rooms::run(hub.clone()));
    tokio::spawn(relay::run(hub.clone()));
    tokio::spawn(crate::doors::sweep_loop());
    tokio::spawn(crate::terminal::core_holders::owed_loop(hub.clone()));
    tokio::spawn(crate::delegation::sweep_loop(hub.clone()));
    #[cfg(unix)]
    tokio::spawn(crate::self_sync::run(hub.clone()));
    tokio::spawn(crate::steps::run(hub.clone()));
    channels::start(hub);
    #[cfg(target_os = "linux")]
    tokio::spawn(screen::supervise_linux_helper(hub.screen.clone()));
}
