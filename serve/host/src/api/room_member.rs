//! The room methods only an invited person has (rooms with people): the rooms they are in, leaving one, muting one for themselves, and adding to a room an
//! agent that was given to them (or taking back one they added), and asking the owner to let someone else in
//! (`proposeRoomInvite`: it only writes a card for the owner; his answer is what creates an invite). The
//! rest of what they do in a room (history, thread, send, react) is the same methods as in their own chat, read and
//! written by the room's rules (`chat::room_post`). Neither is on the owner's or a bot's list of room methods.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::str_arg;
use crate::chat::{room_agents, room_invite, room_post};
use crate::hub::Hub;
use anyhow::Result;
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    // Only a person's own device is asked: the guard let it through, and nobody else has these methods.
    let member = || match principal(&hub.store, caller) {
        Principal::Member(person) => Ok(person),
        _ => Err(NotAllowed("This isn't available to this account.".to_owned())),
    };
    Ok(ControlFlow::Break(match method {
        "myRooms" => json!({"rooms": room_post::my_rooms(hub, &member()?).await}),
        "leaveRoom" => json!({"left": room_post::leave(hub, &member()?, str_arg(&b, "room")?).await?}),
        "muteRoom" => {
            let on = b["on"].as_bool().ok_or_else(|| anyhow::anyhow!("on is required"))?;
            room_post::mute(hub, &member()?, str_arg(&b, "room")?, on).await?;
            json!({})
        }
        "addRoomAgent" => room_agents::add(hub, &member()?, str_arg(&b, "room")?, str_arg(&b, "agent")?).await?,
        "proposeRoomInvite" => {
            room_invite::propose(hub, &member()?, str_arg(&b, "room")?, str_arg(&b, "name")?, b["contact"].as_str())
                .await?
        }
        "removeRoomAgent" => room_agents::remove(hub, &member()?, str_arg(&b, "room")?, str_arg(&b, "agent")?).await?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}
