//! In-memory world session. Cleared on world close so saves never leak.

use crate::ids::player_key;
use runestones_core::{
    CooldownBook, PlayerRecord, RunestoneId, WorldRegistry, decode_world, encode_world,
};

/// Loaded world data plus persistence diagnostics.
#[derive(Clone, Debug)]
pub struct WorldState {
    pub registry: WorldRegistry,
    pub players: Vec<PlayerRecord>,
    pub cooldowns: CooldownBook,
    pub loaded: bool,
    pub dirty: bool,
    pub persist_ok: bool,
    pub persist_note: String,
    pub corrupt_raw: Option<Vec<u8>>,
    pub corrupt_backed_up: bool,
}

impl Default for WorldState {
    fn default() -> Self {
        Self {
            registry: WorldRegistry::new(),
            players: Vec::new(),
            cooldowns: CooldownBook::default(),
            loaded: false,
            dirty: false,
            persist_ok: false,
            persist_note: "unloaded".to_string(),
            corrupt_raw: None,
            corrupt_backed_up: false,
        }
    }
}

impl WorldState {
    pub fn player_mut(&mut self, uuid: u128) -> &mut PlayerRecord {
        let key = player_key(uuid);
        if let Some(index) = self.players.iter().position(|player| player.key == key) {
            return &mut self.players[index];
        }
        self.players.push(PlayerRecord::new(key));
        let last = self.players.len().saturating_sub(1);
        &mut self.players[last]
    }

    pub fn player(&self, uuid: u128) -> Option<&PlayerRecord> {
        let key = player_key(uuid);
        self.players.iter().find(|player| player.key == key)
    }

    pub fn forget_stone_everywhere(&mut self, id: RunestoneId) {
        self.registry.remove(id);
        for player in &mut self.players {
            player.forget(id);
        }
        self.dirty = true;
    }

    pub fn encode(&self) -> Vec<u8> {
        encode_world(&self.registry, &self.players, &self.cooldowns)
    }

    pub fn load_bytes(&mut self, bytes: &[u8]) {
        let decoded = decode_world(bytes);
        self.registry = decoded.registry;
        self.players = decoded.players;
        self.cooldowns = decoded.cooldowns;
        self.loaded = true;
        self.dirty = false;
        if decoded.corrupt {
            self.persist_ok = false;
            self.persist_note = "corrupt save preserved; registry started empty".to_string();
            self.corrupt_raw = Some(bytes.to_vec());
            self.corrupt_backed_up = false;
            log::warn!("runestones: corrupt world save, starting from an empty registry");
        } else {
            self.persist_ok = true;
            self.persist_note = "loaded".to_string();
            self.corrupt_raw = None;
            self.corrupt_backed_up = false;
        }
    }

    pub fn load_empty(&mut self, note: &str) {
        *self = Self::default();
        self.loaded = true;
        self.persist_ok = true;
        self.persist_note = note.to_string();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Deferred inventory work queued out of `use_item` / `use_on`.
#[derive(Clone, Debug)]
pub enum PendingAction {
    Recall {
        player: u128,
        hand_main: bool,
    },
    Bound {
        player: u128,
        hand_main: bool,
    },
    Bind {
        player: u128,
        pos: [i32; 3],
        hand_main: bool,
    },
    OpenTravel {
        player: u128,
        hand_main: bool,
    },
    PromptRename {
        player: u128,
        id: RunestoneId,
    },
}

/// Client-side screen snapshot published by the server.
#[derive(Clone, Debug, Default)]
pub struct ClientUi {
    pub open_requested: bool,
    pub close_requested: bool,
    pub stones: Vec<StoneView>,
    pub selected: usize,
    pub xp: i32,
    pub notice: String,
    pub pending: Option<crate::payloads::ServerMsg>,
    pub rename_mode: bool,
    pub rename_buf: String,
    pub draw_size: [f32; 2],
    pub page: usize,
    pub can_global: bool,
}

/// One row in the teleport screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoneView {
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
