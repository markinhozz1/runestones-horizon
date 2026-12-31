//! FakeHost stand-ins for inventory writes, permission, and chat.
//! FakeHost implements join, dimension, and selected slot, but panics on
//! `inventory_slots`, slot writes, `give_stack`, `permission_level`, and `tell`.

use mod_api::ItemStack;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default)]
struct TestPlayer {
    permission: u8,
    selected_slot: u32,
    slots: BTreeMap<u32, ItemStack>,
    tells: Vec<String>,
}

fn players() -> &'static Mutex<BTreeMap<u128, TestPlayer>> {
    static PLAYERS: OnceLock<Mutex<BTreeMap<u128, TestPlayer>>> = OnceLock::new();
    PLAYERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub fn reset() {
    if let Ok(mut guard) = players().lock() {
        guard.clear();
    }
}

fn with_player<R>(uuid: u128, f: impl FnOnce(&mut TestPlayer) -> R) -> Option<R> {
    let mut guard = players().lock().ok()?;
    Some(f(guard.entry(uuid).or_default()))
}

pub fn set_permission(uuid: u128, level: u8) {
    let _ = with_player(uuid, |player| player.permission = level);
}

pub fn permission(uuid: u128) -> u8 {
    with_player(uuid, |player| player.permission).unwrap_or(0)
}

pub fn selected_slot(uuid: u128) -> u32 {
    with_player(uuid, |player| player.selected_slot).unwrap_or(0)
}

pub fn set_slot(uuid: u128, slot: u32, stack: Option<ItemStack>) {
    let _ = with_player(uuid, |player| match stack {
        Some(stack) => {
            player.slots.insert(slot, stack);
        }
        None => {
            player.slots.remove(&slot);
        }
    });
}

pub fn slot(uuid: u128, slot: u32) -> Option<ItemStack> {
    with_player(uuid, |player| player.slots.get(&slot).cloned()).flatten()
}

pub fn inventory_slots(uuid: u128) -> Vec<(u32, ItemStack)> {
    with_player(uuid, |player| {
        player
            .slots
            .iter()
            .map(|(slot, stack)| (*slot, stack.clone()))
            .collect()
    })
    .unwrap_or_default()
}

pub fn give_stack(uuid: u128, stack: ItemStack) -> Result<(), String> {
    with_player(uuid, |player| {
        for slot in 0..36 {
            if let std::collections::btree_map::Entry::Vacant(entry) = player.slots.entry(slot) {
                entry.insert(stack);
                return Ok(());
            }
        }
        Err("inventory full".to_string())
    })
    .unwrap_or_else(|| Err("test inventory lock poisoned".to_string()))
}

pub fn record_tell(uuid: u128, line: String) {
    let _ = with_player(uuid, |player| player.tells.push(line));
}

pub fn tells(uuid: u128) -> Vec<String> {
    with_player(uuid, |player| player.tells.clone()).unwrap_or_default()
}
