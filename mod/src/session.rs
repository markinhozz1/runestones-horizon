//! Process-wide session caches. Locks are never held across host calls.

use crate::state::{ClientUi, PendingAction, WorldState};
use std::sync::{Mutex, OnceLock};

fn world_lock() -> &'static Mutex<WorldState> {
    static WORLD: OnceLock<Mutex<WorldState>> = OnceLock::new();
    WORLD.get_or_init(|| Mutex::new(WorldState::default()))
}

static PENDING: Mutex<Vec<PendingAction>> = Mutex::new(Vec::new());

fn client_lock() -> &'static Mutex<ClientUi> {
    static CLIENT: OnceLock<Mutex<ClientUi>> = OnceLock::new();
    CLIENT.get_or_init(|| Mutex::new(ClientUi::default()))
}

pub fn with_world<R>(f: impl FnOnce(&mut WorldState) -> R) -> Option<R> {
    match world_lock().lock() {
        Ok(mut guard) => Some(f(&mut guard)),
        Err(_) => {
            log::error!("runestones: world lock poisoned");
            None
        }
    }
}

pub fn queue(action: PendingAction) {
    if let Ok(mut guard) = PENDING.lock() {
        guard.push(action);
    } else {
        log::error!("runestones: pending lock poisoned");
    }
}

pub fn take_pending() -> Vec<PendingAction> {
    match PENDING.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => {
            log::error!("runestones: pending lock poisoned");
            Vec::new()
        }
    }
}

pub fn with_client<R>(f: impl FnOnce(&mut ClientUi) -> R) -> Option<R> {
    match client_lock().lock() {
        Ok(mut guard) => Some(f(&mut guard)),
        Err(_) => {
            log::error!("runestones: client lock poisoned");
            None
        }
    }
}

pub fn clear_all() {
    let _ = with_world(|world| world.clear());
    if let Ok(mut pending) = PENDING.lock() {
        pending.clear();
    }
    let _ = with_client(|ui| *ui = ClientUi::default());
}

pub fn clear_player_pending(player: u128) {
    if let Ok(mut pending) = PENDING.lock() {
        pending.retain(|action| match action {
            PendingAction::Recall { player: id, .. }
            | PendingAction::Bound { player: id, .. }
            | PendingAction::Bind { player: id, .. }
            | PendingAction::OpenTravel { player: id, .. }
            | PendingAction::PromptRename { player: id, .. } => *id != player,
        });
    }
}
