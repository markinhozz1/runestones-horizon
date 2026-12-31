//! Typed play payloads that open the client screen and send travel actions back.

use crate::ids::{PAYLOAD_ACTION, PAYLOAD_OPEN, PAYLOAD_VERSION};
use crate::state::StoneView;
use mod_api::{PayloadCodec, PayloadId, ToClient, ToServer};
use std::sync::OnceLock;

/// Server to client.
#[derive(Clone, Debug, PartialEq, Eq, PayloadCodec)]
pub enum ClientMsg {
    Open {
        stones: Vec<StoneWire>,
        xp: i32,
        can_global: bool,
        prompt_rename_id: i64,
    },
    Close,
    Notice {
        text: String,
    },
}

/// Client to server.
#[derive(Clone, Debug, PartialEq, Eq, PayloadCodec)]
pub enum ServerMsg {
    Travel { id: i64 },
    Rename { id: i64, name: String },
    ToggleGlobal { id: i64 },
    Close,
}

/// Wire form of one runestone row.
#[derive(Clone, Debug, PartialEq, Eq, PayloadCodec)]
pub struct StoneWire {
    pub id: i64,
    pub name: String,
    pub dimension: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub cost: i32,
    pub owned: bool,
    pub global: bool,
}

impl From<&StoneView> for StoneWire {
    fn from(view: &StoneView) -> Self {
        Self {
            id: view.id,
            name: view.name.clone(),
            dimension: view.dimension.clone(),
            x: view.x,
            y: view.y,
            z: view.z,
            cost: view.cost,
            owned: view.owned,
            global: view.global,
        }
    }
}

impl From<StoneWire> for StoneView {
    fn from(wire: StoneWire) -> Self {
        Self {
            id: wire.id,
            name: wire.name,
            dimension: wire.dimension,
            x: wire.x,
            y: wire.y,
            z: wire.z,
            cost: wire.cost,
            owned: wire.owned,
            global: wire.global,
        }
    }
}

static TO_CLIENT: OnceLock<ToClient<ClientMsg>> = OnceLock::new();
static TO_SERVER: OnceLock<ToServer<ServerMsg>> = OnceLock::new();

pub fn to_client() -> Option<&'static ToClient<ClientMsg>> {
    TO_CLIENT.get()
}

pub fn to_server() -> Option<&'static ToServer<ServerMsg>> {
    TO_SERVER.get()
}

pub fn register(registrar: &mut dyn mod_api::Registrar) {
    let mut payloads = registrar.payload_handlers();
    let mut typed = payloads.registrar(PAYLOAD_VERSION);
    let client = typed.play_to_client_typed(
        PayloadId(PAYLOAD_OPEN.to_string()),
        crate::ui::on_client_msg,
    );
    let server = typed.play_to_server_typed(
        PayloadId(PAYLOAD_ACTION.to_string()),
        crate::game::on_server_msg,
    );
    let _ = TO_CLIENT.set(client);
    let _ = TO_SERVER.set(server);
}
