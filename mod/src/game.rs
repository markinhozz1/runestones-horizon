//! Host-facing gameplay: load, persist, discover, teleport, bind, and item use.

use crate::ids::{self, is_runestone_block, player_key};
use crate::payloads::{self, ClientMsg, ServerMsg, StoneWire};
use crate::session;
use crate::state::{PendingAction, StoneView};
#[cfg(not(test))]
use crate::store::HostStore;
use crate::store::WorldStore;
use horizon_core::nbt::JavaString;
use mod_api::{Compound, Hand, IPayloadContext, PlayerRef, ServerHost, Tag, Text};
use runestones_core::{
    Arrival, BindStackPlan, BlockPos, CostInput, ItemUseResult, RenameError, RunestoneId,
    TRAVEL_STONE_MAX_DAMAGE, TeleportDecision, TeleportDeny, TeleportRequest, Visibility,
    apply_travel_stone_use, consume_scroll, decide_teleport, is_safe_floor, may_access_runestone,
    plan_bound_scroll_bind, slot_can_receive_bound, xp_cost,
};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

fn travel_stone_hands() -> &'static Mutex<BTreeMap<u128, bool>> {
    static HANDS: OnceLock<Mutex<BTreeMap<u128, bool>>> = OnceLock::new();
    HANDS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub fn set_travel_stone_hand(player: u128, hand_main: bool) {
    if let Ok(mut guard) = travel_stone_hands().lock() {
        guard.insert(player, hand_main);
    }
}

pub fn take_travel_stone_hand(player: u128) -> Option<bool> {
    travel_stone_hands().lock().ok()?.remove(&player)
}

pub fn clear_travel_stone_hand(player: u128) {
    if let Ok(mut guard) = travel_stone_hands().lock() {
        guard.remove(&player);
    }
}

fn clear_all_travel_stone_hands() {
    if let Ok(mut guard) = travel_stone_hands().lock() {
        guard.clear();
    }
}

pub fn tell_text(host: &mut dyn ServerHost, player: PlayerRef, text: Text) {
    #[cfg(test)]
    {
        let _ = host;
        crate::test_host::record_tell(player.uuid(), text.plain());
    }
    #[cfg(not(test))]
    {
        let _ = player.tell(host, text);
    }
}

pub fn tell(host: &mut dyn ServerHost, player: PlayerRef, line: impl Into<String>) {
    tell_text(host, player, Text::literal(line.into()));
}

pub fn tell_tr(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    key: &str,
    fallback: &str,
    args: Vec<Text>,
) {
    tell_text(host, player, Text::translate_with_fallback(key, fallback, args));
}

pub fn permission_of(host: &dyn ServerHost, player: PlayerRef) -> u8 {
    #[cfg(test)]
    {
        let _ = host;
        crate::test_host::permission(player.uuid())
    }
    #[cfg(not(test))]
    {
        player.permission_level(host).unwrap_or(0)
    }
}

fn read_save(host: &dyn ServerHost) -> Result<Option<Vec<u8>>, String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::store::test_store().read()
    }
    #[cfg(not(test))]
    {
        HostStore::new(host).read()
    }
}

fn write_save(host: &dyn ServerHost, bytes: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::store::test_store().write(bytes)
    }
    #[cfg(not(test))]
    {
        HostStore::new(host).write(bytes)
    }
}

fn write_named_backup(host: &dyn ServerHost, name: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::store::test_store().write_named_backup(name, bytes)
    }
    #[cfg(not(test))]
    {
        HostStore::new(host).write_named_backup(name, bytes)
    }
}

fn read_named_backup(host: &dyn ServerHost, name: &str) -> Result<Option<Vec<u8>>, String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::store::test_store().read_named_backup(name)
    }
    #[cfg(not(test))]
    {
        HostStore::new(host).read_named_backup(name)
    }
}

fn backup_name(index: u32) -> String {
    if index == 0 {
        ids::SAVE_BACKUP.to_string()
    } else {
        format!("{}.{}", ids::SAVE_BACKUP, index)
    }
}

fn backup_corrupt_save(host: &dyn ServerHost) {
    let pending = session::with_world(|world| {
        if world.corrupt_backed_up {
            return None;
        }
        world.corrupt_raw.clone()
    })
    .flatten();
    let Some(bytes) = pending else {
        return;
    };
    for index in 0..ids::SAVE_BACKUP_LIMIT {
        let name = backup_name(index);
        match read_named_backup(host, &name) {
            Ok(Some(existing)) if existing == bytes => {
                log::warn!("runestones: corrupt world.tsv already backed up to {name}");
                let _ = session::with_world(|world| world.corrupt_backed_up = true);
                return;
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                match write_named_backup(host, &name, &bytes) {
                    Ok(()) => {
                        log::warn!("runestones: backed up corrupt world.tsv to {name}");
                        let _ = session::with_world(|world| world.corrupt_backed_up = true);
                    }
                    Err(err) => {
                        log::warn!("runestones: could not back up corrupt save: {err}");
                    }
                }
                return;
            }
            Err(err) => {
                log::warn!("runestones: could not read corrupt backup {name}: {err}");
                return;
            }
        }
    }
    log::warn!("runestones: no free corrupt backup slot remains");
}

pub fn ensure_loaded(host: &dyn ServerHost) {
    let already = session::with_world(|world| world.loaded).unwrap_or(false);
    if already {
        return;
    }
    match read_save(host) {
        Ok(Some(bytes)) => {
            let _ = session::with_world(|world| world.load_bytes(&bytes));
            backup_corrupt_save(host);
        }
        Ok(None) => {
            let _ = session::with_world(|world| world.load_empty("new world"));
        }
        Err(err) => {
            log::warn!("runestones: could not read world save: {err}");
            let _ = session::with_world(|world| {
                world.load_empty("persistence unavailable");
                world.persist_ok = false;
                world.persist_note = err;
            });
        }
    }
}

pub fn flush(host: &dyn ServerHost) {
    backup_corrupt_save(host);
    let blocked =
        session::with_world(|world| world.corrupt_raw.is_some() && !world.corrupt_backed_up)
            .unwrap_or(false);
    if blocked {
        log::warn!("runestones: refusing to overwrite a corrupt save before its backup exists");
        return;
    }
    let snapshot = session::with_world(|world| {
        if !world.loaded || !world.dirty {
            return None;
        }
        Some(world.encode())
    })
    .flatten();
    let Some(bytes) = snapshot else {
        return;
    };
    match write_save(host, &bytes) {
        Ok(()) => {
            let _ = session::with_world(|world| {
                world.dirty = false;
                world.persist_ok = true;
                world.persist_note = "saved".to_string();
            });
        }
        Err(err) => {
            log::warn!("runestones: could not write world save: {err}");
            let _ = session::with_world(|world| {
                world.persist_ok = false;
                world.persist_note = err;
            });
        }
    }
}

pub fn flush_and_clear(host: &dyn ServerHost) {
    flush(host);
    clear_all_travel_stone_hands();
    session::clear_all();
}

fn dimension_of(host: &dyn ServerHost, player: PlayerRef) -> String {
    player
        .dimension(host)
        .map(|id| id.to_string())
        .unwrap_or_else(|| host.dimension().to_string())
}

fn player_block(host: &dyn ServerHost, player: PlayerRef) -> BlockPos {
    player
        .entity()
        .block_position(host)
        .map(|pos| BlockPos::new(pos[0], pos[1], pos[2]))
        .unwrap_or(BlockPos::new(0, 64, 0))
}

fn now_tick(host: &dyn ServerHost, player: PlayerRef) -> u64 {
    player
        .level(host)
        .and_then(|level| level.game_time(host))
        .unwrap_or(0)
        .max(0) as u64
}

fn xp_points(host: &dyn ServerHost, player: PlayerRef) -> u32 {
    player
        .experience(host)
        .map(|xp| xp.total.max(0) as u32)
        .unwrap_or(0)
}

fn creative(host: &dyn ServerHost, player: PlayerRef) -> bool {
    player.has_infinite_materials(host) == Some(true)
}

fn is_op(host: &dyn ServerHost, player: PlayerRef) -> bool {
    permission_of(host, player) >= 2
}

/// Charge `cost` XP points from `player`.
///
/// `horizon-mod-api` only exposes `give_levels` (signed) and
/// `give_experience_points` (unsigned, Mending-aware); there is no
/// `set_experience_points` or negative points method. To avoid an arbitrary
/// `-10_000` constant, this drops exactly `xp.level` levels (plus one to clamp
/// progress/total to 0, safe even at `i32::MAX`) and restores `remaining`.
fn charge_xp(host: &mut dyn ServerHost, player: PlayerRef, cost: u32) -> bool {
    if cost == 0 {
        return true;
    }
    if cost > i32::MAX as u32 {
        return false;
    }
    let Some(xp) = player.experience(host) else {
        return false;
    };
    if xp.total < cost as i32 {
        return false;
    }
    let remaining = (xp.total as u32).saturating_sub(cost);
    if remaining > i32::MAX as u32 {
        return false;
    }
    let cleared = if xp.level > 0 {
        player.give_levels(host, -xp.level) && player.give_levels(host, -1)
    } else {
        player.give_levels(host, -1)
    };
    if !cleared {
        return false;
    }
    if remaining > 0 && !player.give_experience_points(host, remaining) {
        log::warn!(
            "runestones: failed to restore {remaining} XP points after charging {cost}"
        );
        return false;
    }
    true
}

fn chunk_is_loaded(host: &dyn ServerHost, dimension: &str, pos: [i32; 3]) -> bool {
    host.level(dimension)
        .is_some_and(|level| level.is_loaded(host, pos))
}

fn block_id_at(host: &dyn ServerHost, dimension: &str, pos: [i32; 3]) -> Option<String> {
    let level = host.level(dimension)?;
    if !level.is_loaded(host, pos) {
        return None;
    }
    let key = level.block(host, pos)?;
    Some(key.id(host))
}

fn is_passable(host: &dyn ServerHost, dimension: &str, pos: [i32; 3]) -> bool {
    match block_id_at(host, dimension, pos).as_deref() {
        Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air") => true,
        Some(_) => false,
        None => false,
    }
}

fn is_support(host: &dyn ServerHost, dimension: &str, pos: [i32; 3]) -> bool {
    match block_id_at(host, dimension, pos) {
        Some(id) => is_safe_floor(&id),
        None => false,
    }
}

/// OP level 2 may toggle a runestone between Personal and Global.
pub fn may_toggle_global(permission_level: u8) -> bool {
    permission_level >= 2
}

fn find_arrival(host: &dyn ServerHost, dimension: &str, stone: BlockPos) -> Option<[f64; 3]> {
    for candidate in Arrival::candidates(stone) {
        let feet = [candidate.x, candidate.y, candidate.z];
        let head = [candidate.x, candidate.y.saturating_add(1), candidate.z];
        let below = [candidate.x, candidate.y.saturating_sub(1), candidate.z];
        if is_passable(host, dimension, feet)
            && is_passable(host, dimension, head)
            && is_support(host, dimension, below)
        {
            return Some([
                candidate.x as f64 + 0.5,
                candidate.y as f64,
                candidate.z as f64 + 0.5,
            ]);
        }
    }
    None
}

fn deny_message(deny: &TeleportDeny) -> Text {
    match deny {
        TeleportDeny::UnknownTarget | TeleportDeny::TargetMissing => {
            Text::translate_with_fallback(
                "runestones.msg.missing",
                "That runestone is gone.",
                Vec::new(),
            )
        }
        TeleportDeny::NotDiscovered => Text::translate_with_fallback(
            "runestones.msg.unknown",
            "You have not discovered that runestone.",
            Vec::new(),
        ),
        TeleportDeny::Cooldown { remaining_ticks } => Text::translate_with_fallback(
            "runestones.msg.cooldown",
            "The runes are still settling (%s ticks).",
            vec![Text::literal(remaining_ticks.to_string())],
        ),
        TeleportDeny::InsufficientXp { needed, .. } => Text::translate_with_fallback(
            "runestones.msg.xp",
            "You need %s XP to travel there.",
            vec![Text::literal(needed.to_string())],
        ),
        TeleportDeny::UnsafeArrival => Text::translate_with_fallback(
            "runestones.msg.unsafe",
            "There is no safe place to arrive.",
            Vec::new(),
        ),
    }
}

pub fn is_registered_at(dimension: &str, pos: [i32; 3]) -> bool {
    session::with_world(|world| {
        world
            .registry
            .at(dimension, BlockPos::new(pos[0], pos[1], pos[2]))
            .is_some()
    })
    .unwrap_or(false)
}

pub fn prune_missing_loaded(host: &mut dyn ServerHost, player: PlayerRef) {
    let uuid = player.uuid();
    let key = player_key(uuid);
    let candidates: Vec<(RunestoneId, String, [i32; 3])> = session::with_world(|world| {
        let record = world
            .player(uuid)
            .cloned()
            .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()));
        world
            .registry
            .visible_to(&key, &record)
            .into_iter()
            .map(|stone| {
                (
                    stone.id,
                    stone.dimension.clone(),
                    [stone.pos.x, stone.pos.y, stone.pos.z],
                )
            })
            .collect()
    })
    .unwrap_or_default();
    let mut missing = Vec::new();
    for (id, dimension, pos) in candidates {
        // Never prune stones in unloaded dimensions or unloaded chunks.
        // Cross-dimension levels (e.g. Overworld while in the Nether) remain
        // registered on the host even when far-away chunks are not loaded.
        if !chunk_is_loaded(host, &dimension, pos) {
            continue;
        }
        if let Some(block_id) = block_id_at(host, &dimension, pos)
            && !is_runestone_block(&block_id)
        {
            missing.push(id);
        }
    }
    if missing.is_empty() {
        return;
    }
    let _ = session::with_world(|world| {
        for id in missing {
            world.forget_stone_everywhere(id);
        }
    });
    flush(host);
}

pub fn register_placed(
    host: &mut dyn ServerHost,
    dimension: &str,
    pos: [i32; 3],
    owner: u128,
    block_id: &str,
) -> Option<RunestoneId> {
    ensure_loaded(host);
    let id = session::with_world(|world| {
        let id = world.registry.register(
            dimension,
            BlockPos::new(pos[0], pos[1], pos[2]),
            &player_key(owner),
            block_id,
            Visibility::Personal,
        );
        world.player_mut(owner).discover(id);
        world.dirty = true;
        id
    });
    flush(host);
    id
}

pub fn remove_broken(host: &mut dyn ServerHost, dimension: &str, pos: [i32; 3]) {
    ensure_loaded(host);
    let removed = session::with_world(|world| {
        world
            .registry
            .remove_at(dimension, BlockPos::new(pos[0], pos[1], pos[2]))
            .map(|stone| stone.id)
    })
    .flatten();
    if let Some(id) = removed {
        let _ = session::with_world(|world| world.forget_stone_everywhere(id));
        flush(host);
    }
}

pub fn activate_and_open(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) {
    ensure_loaded(host);
    let dimension = dimension_of(host, player);
    let uuid = player.uuid();
    let key = player_key(uuid);
    let outcome = session::with_world(|world| {
        let Some(stone) = world
            .registry
            .at(&dimension, BlockPos::new(pos[0], pos[1], pos[2]))
            .cloned()
        else {
            return Err("That runestone is not registered.".to_string());
        };
        let visible = stone.visibility == Visibility::Global
            || stone.owner == key
            || world
                .player(uuid)
                .is_some_and(|record| record.knows(stone.id));
        if !visible {
            return Err("You have not discovered that runestone.".to_string());
        }
        let already = world
            .player(uuid)
            .is_some_and(|record| record.knows(stone.id));
        let record = world.player_mut(uuid);
        record.discover(stone.id);
        world.dirty = true;
        Ok((stone.name, already))
    });
    match outcome {
        Some(Ok((name, already))) => {
            if already {
                tell_tr(
                    host,
                    player,
                    "runestones.msg.already",
                    "You already know %s.",
                    vec![Text::literal(name)],
                );
            } else {
                tell_tr(
                    host,
                    player,
                    "runestones.msg.discovered",
                    "You attune to %s.",
                    vec![Text::literal(name)],
                );
            }
            flush(host);
            clear_travel_stone_hand(uuid);
            open_screen(host, player);
        }
        Some(Err(message)) => {
            if message == "You have not discovered that runestone." {
                tell_tr(
                    host,
                    player,
                    "runestones.msg.unknown",
                    "You have not discovered that runestone.",
                    Vec::new(),
                );
            } else {
                tell(host, player, message);
            }
        }
        None => tell(host, player, "Runestones are unavailable right now."),
    }
}

fn stone_views(host: &dyn ServerHost, player: PlayerRef) -> Vec<StoneView> {
    let uuid = player.uuid();
    let key = player_key(uuid);
    let from_dim = dimension_of(host, player);
    let from = player_block(host, player);
    let creative = creative(host, player);
    session::with_world(|world| {
        let record = world
            .player(uuid)
            .cloned()
            .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()));
        world
            .registry
            .visible_to(&key, &record)
            .into_iter()
            .map(|stone| {
                let cost = xp_cost(CostInput {
                    from_dimension: &from_dim,
                    from,
                    to_dimension: &stone.dimension,
                    to: stone.pos,
                    creative,
                });
                StoneView {
                    id: stone.id.get() as i64,
                    name: stone.name.clone(),
                    dimension: stone.dimension.clone(),
                    x: stone.pos.x,
                    y: stone.pos.y,
                    z: stone.pos.z,
                    cost: cost as i32,
                    owned: stone.owner == key,
                    global: stone.visibility == Visibility::Global,
                }
            })
            .collect()
    })
    .unwrap_or_default()
}

pub fn open_screen(host: &mut dyn ServerHost, player: PlayerRef) {
    open_screen_with_rename(host, player, None);
}

pub fn open_screen_with_rename(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prompt_rename_id: Option<RunestoneId>,
) {
    prune_missing_loaded(host, player);
    let stones = stone_views(host, player);
    let xp = xp_points(host, player) as i32;
    let can_global = may_toggle_global(permission_of(host, player));
    if let Some(to_client) = payloads::to_client() {
        let wires = stones.iter().map(StoneWire::from).collect();
        let _ = to_client.send(
            host,
            player,
            &ClientMsg::Open {
                stones: wires,
                xp,
                can_global,
                prompt_rename_id: prompt_rename_id.map(|id| id.get() as i64).unwrap_or(0),
            },
        );
    } else {
        tell(host, player, "The runestone screen is not ready.");
    }
}

pub fn travel_to(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    target: RunestoneId,
    bypass_rules: bool,
) -> bool {
    ensure_loaded(host);
    let uuid = player.uuid();
    let key = player_key(uuid);
    let from_dim = dimension_of(host, player);
    let from = player_block(host, player);
    let tick = now_tick(host, player);
    let xp = xp_points(host, player);
    let creative = creative(host, player);

    let stone = session::with_world(|world| world.registry.get(target).cloned()).flatten();
    let Some(stone) = stone else {
        tell_tr(
            host,
            player,
            "runestones.msg.missing",
            "That runestone is gone.",
            Vec::new(),
        );
        return false;
    };

    let target_pos = [stone.pos.x, stone.pos.y, stone.pos.z];
    let chunk_loaded = chunk_is_loaded(host, &stone.dimension, target_pos);
    let confirmed_missing = if chunk_loaded {
        block_id_at(host, &stone.dimension, target_pos)
            .is_some_and(|id| !is_runestone_block(&id))
    } else {
        false
    };
    let present = !confirmed_missing;
    if confirmed_missing {
        let _ = session::with_world(|world| world.forget_stone_everywhere(target));
        flush(host);
        tell_tr(
            host,
            player,
            "runestones.msg.missing",
            "That runestone is gone.",
            Vec::new(),
        );
        return false;
    }

    let arrival = if chunk_loaded {
        find_arrival(host, &stone.dimension, stone.pos).or_else(|| {
            if stone.dimension != from_dim {
                let fallback = Arrival::in_front_of(stone.pos);
                Some([fallback.x, fallback.y, fallback.z])
            } else {
                None
            }
        })
    } else {
        // An unloaded dimension or chunk will load when teleporting.
        // Keep the registry entry and travel with the default arrival offset.
        let fallback = Arrival::in_front_of(stone.pos);
        Some([fallback.x, fallback.y, fallback.z])
    };
    let record = session::with_world(|world| {
        world
            .player(uuid)
            .cloned()
            .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()))
    })
    .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()));
    let cooldowns = session::with_world(|world| world.cooldowns.clone())
        .unwrap_or_else(runestones_core::CooldownBook::default);
    let registry = session::with_world(|world| world.registry.clone())
        .unwrap_or_else(runestones_core::WorldRegistry::new);

    let decision = decide_teleport(TeleportRequest {
        registry: &registry,
        player: &record,
        target,
        from_dimension: &from_dim,
        from,
        xp_points: xp,
        creative,
        bypass_rules,
        now_tick: tick,
        cooldowns: &cooldowns,
        player_key: &key,
        target_block_present: present,
        arrival_safe: arrival.is_some(),
    });

    match decision {
        TeleportDecision::Deny(deny) => {
            tell_text(host, player, deny_message(&deny));
            false
        }
        TeleportDecision::Allow { xp_cost } => {
            let Some(dest) = arrival else {
                tell_tr(
                    host,
                    player,
                    "runestones.msg.unsafe",
                    "There is no safe place to arrive.",
                    Vec::new(),
                );
                return false;
            };
            if xp_cost > 0 && xp_points(host, player) < xp_cost {
                tell_tr(
                    host,
                    player,
                    "runestones.msg.xp",
                    "You need %s XP to travel there.",
                    vec![Text::literal(xp_cost.to_string())],
                );
                return false;
            }
            let moved = if stone.dimension == from_dim {
                player.entity().teleport_to(host, dest, None)
            } else {
                player
                    .entity()
                    .teleport_to_level(host, &stone.dimension, dest, None)
            };
            if !moved {
                tell(host, player, "The runes could not carry you there.");
                return false;
            }
            if !charge_xp(host, player, xp_cost) {
                log::warn!(
                    "runestones: teleport succeeded but could not charge {xp_cost} XP"
                );
            }
            let _ = session::with_world(|world| {
                world.player_mut(uuid).discover(target);
                if !bypass_rules {
                    world.cooldowns.start(&key, tick);
                }
                world.dirty = true;
            });
            flush(host);
            tell_tr(
                host,
                player,
                "runestones.msg.teleported",
                "The runes carry you to %s.",
                vec![Text::literal(stone.name)],
            );
            true
        }
    }
}

pub fn travel_home(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    ensure_loaded(host);
    let home =
        session::with_world(|world| world.player(player.uuid()).and_then(|p| p.home())).flatten();
    match home {
        Some(id) => travel_to(host, player, id, false),
        None => {
            tell_tr(
                host,
                player,
                "runestones.msg.no_home",
                "You have not activated a runestone yet.",
                Vec::new(),
            );
            false
        }
    }
}

fn bound_id(stack: &mod_api::ItemStack) -> Option<RunestoneId> {
    let components = stack.components()?;
    let tag = components
        .as_nbt()
        .get(&JavaString::from(ids::CUSTOM_DATA))?;
    let Tag::Compound(data) = tag else {
        return None;
    };
    match data.get(&JavaString::from(ids::BOUND_ID_KEY)) {
        Some(Tag::Long(id)) if *id > 0 => Some(RunestoneId::from_raw(*id as u64)),
        Some(Tag::Int(id)) if *id > 0 => Some(RunestoneId::from_raw(*id as u64)),
        _ => None,
    }
}

fn write_bound(stack: &mut mod_api::ItemStack, id: RunestoneId) {
    let mut data = Compound::new();
    data.insert(
        JavaString::from(ids::BOUND_ID_KEY),
        Tag::Long(id.get() as i64),
    );
    let mut patch = Compound::new();
    patch.insert(JavaString::from(ids::CUSTOM_DATA), Tag::Compound(data));
    let _ = stack.apply_components(&patch);
}

fn hand_slot(player: PlayerRef, host: &dyn ServerHost, main: bool) -> Option<u32> {
    if main {
        #[cfg(test)]
        {
            let _ = host;
            Some(crate::test_host::selected_slot(player.uuid()))
        }
        #[cfg(not(test))]
        {
            player.selected_slot(host).map(|slot| slot as u32)
        }
    } else {
        Some(40)
    }
}

fn read_inventory_slots(
    host: &dyn ServerHost,
    player: PlayerRef,
) -> Option<Vec<(u32, mod_api::ItemStack)>> {
    #[cfg(test)]
    {
        let _ = host;
        Some(crate::test_host::inventory_slots(player.uuid()))
    }
    #[cfg(not(test))]
    {
        player.inventory_slots(host)
    }
}

fn write_inventory_slot(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    slot: u32,
    stack: Option<mod_api::ItemStack>,
) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::test_host::set_slot(player.uuid(), slot, stack);
        Ok(())
    }
    #[cfg(not(test))]
    {
        player
            .set_inventory_slot(host, slot, stack)
            .map_err(|err| format!("{err:?}"))
    }
}

fn give_player_stack(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    stack: mod_api::ItemStack,
) -> Result<(), String> {
    #[cfg(test)]
    {
        let _ = host;
        crate::test_host::give_stack(player.uuid(), stack)
    }
    #[cfg(not(test))]
    {
        player
            .give_stack(host, stack)
            .map_err(|err| format!("{err:?}"))
    }
}

fn mutate_hand(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    main: bool,
    edit: impl FnOnce(&mut mod_api::ItemStack) -> Option<mod_api::ItemStack>,
) {
    let Some(slot) = hand_slot(player, host, main) else {
        return;
    };
    let Some(slots) = read_inventory_slots(host, player) else {
        return;
    };
    let Some((_, mut stack)) = slots.into_iter().find(|(index, _)| *index == slot) else {
        return;
    };
    let next = edit(&mut stack);
    let _ = write_inventory_slot(host, player, slot, next);
}

pub fn process_pending(host: &mut dyn ServerHost) {
    let pending = session::take_pending();
    for action in pending {
        match action {
            PendingAction::Recall { player, hand_main } => {
                if let Some(handle) = host.player(player)
                    && travel_home(host, handle)
                {
                    consume_held_scroll(host, handle, hand_main);
                }
            }
            PendingAction::Bound { player, hand_main } => {
                if let Some(handle) = host.player(player) {
                    use_bound_scroll(host, handle, hand_main);
                }
            }
            PendingAction::Bind {
                player,
                pos,
                hand_main,
            } => {
                if let Some(handle) = host.player(player) {
                    bind_scroll(host, handle, pos, hand_main);
                }
            }
            PendingAction::OpenTravel { player, hand_main } => {
                if let Some(handle) = host.player(player) {
                    set_travel_stone_hand(player, hand_main);
                    open_screen(host, handle);
                }
            }
            PendingAction::PromptRename { player, id } => {
                if let Some(handle) = host.player(player) {
                    clear_travel_stone_hand(player);
                    open_screen_with_rename(host, handle, Some(id));
                }
            }
        }
    }
}

fn consume_held_scroll(host: &mut dyn ServerHost, player: PlayerRef, main: bool) {
    let infinite = creative(host, player);
    mutate_hand(host, player, main, |stack| {
        match consume_scroll(stack.count(), infinite) {
            ItemUseResult::Consumed => stack.clone().shrink(1),
            _ => Some(stack.clone()),
        }
    });
}

fn wear_travel_stone(host: &mut dyn ServerHost, player: PlayerRef, main: bool) {
    let infinite = creative(host, player);
    mutate_hand(host, player, main, |stack| {
        match apply_travel_stone_use(stack.damage(), infinite) {
            ItemUseResult::Kept => Some(stack.clone()),
            ItemUseResult::Damaged { damage, broken } => {
                if broken || damage >= TRAVEL_STONE_MAX_DAMAGE {
                    None
                } else {
                    let mut next = stack.clone();
                    next.set_damage(damage);
                    Some(next)
                }
            }
            _ => Some(stack.clone()),
        }
    });
}

fn use_bound_scroll(host: &mut dyn ServerHost, player: PlayerRef, main: bool) {
    let Some(slot) = hand_slot(player, host, main) else {
        return;
    };
    let Some(slots) = read_inventory_slots(host, player) else {
        return;
    };
    let Some((_, stack)) = slots.into_iter().find(|(index, _)| *index == slot) else {
        return;
    };
    let Some(id) = bound_id(&stack) else {
        tell_tr(
            host,
            player,
            "runestones.msg.unbound",
            "This Bound Scroll is not bound to a runestone.",
            Vec::new(),
        );
        return;
    };
    if travel_to(host, player, id, false) {
        consume_held_scroll(host, player, main);
    }
}

/// Bind the held Bound Scroll to the runestone at `pos`.
///
/// Access matches travel visibility, and OP level 2 may bind a hidden personal
/// stone. Discovery is recorded only after the scroll is actually bound.
pub fn bind_scroll(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3], main: bool) {
    ensure_loaded(host);
    let dimension = dimension_of(host, player);
    let uuid = player.uuid();
    let key = player_key(uuid);
    let permission = permission_of(host, player);
    let stone = session::with_world(|world| {
        world
            .registry
            .at(&dimension, BlockPos::new(pos[0], pos[1], pos[2]))
            .cloned()
    })
    .flatten();
    let Some(stone) = stone else {
        tell(host, player, "That runestone is not registered.");
        return;
    };
    let discovered = session::with_world(|world| {
        world
            .player(uuid)
            .is_some_and(|record| record.knows(stone.id))
    })
    .unwrap_or(false);
    if !may_access_runestone(stone.visibility, &stone.owner, &key, discovered, permission) {
        tell_tr(
            host,
            player,
            "runestones.msg.unknown",
            "You have not discovered that runestone.",
            Vec::new(),
        );
        return;
    }

    let Some(slot) = hand_slot(player, host, main) else {
        return;
    };
    let Some(slots) = read_inventory_slots(host, player) else {
        return;
    };
    let Some((_, stack)) = slots.iter().find(|(index, _)| *index == slot).cloned() else {
        return;
    };
    let original = stack.clone();
    let has_space = inventory_has_bound_space(host, &slots, slot, stone.id);
    match plan_bound_scroll_bind(stack.count(), has_space) {
        BindStackPlan::Missing => {}
        BindStackPlan::InPlace => {
            let mut next = stack;
            write_bound(&mut next, stone.id);
            if write_inventory_slot(host, player, slot, Some(next)).is_err() {
                tell(host, player, "The scroll could not be bound.");
                return;
            }
            discover_for_player(uuid, stone.id);
            flush(host);
            tell_tr(
                host,
                player,
                "runestones.msg.bound",
                "The scroll is bound to %s.",
                vec![Text::literal(stone.name)],
            );
        }
        BindStackPlan::SplitOne { remaining } => {
            let mut bound = stack.clone();
            if bound.set_count(1).is_err() {
                tell(host, player, "The scroll could not be bound.");
                return;
            }
            write_bound(&mut bound, stone.id);
            let leftover = if remaining == 0 {
                None
            } else {
                let mut rest = stack;
                if rest.set_count(remaining).is_err() {
                    tell(host, player, "The scroll could not be bound.");
                    return;
                }
                Some(rest)
            };
            if write_inventory_slot(host, player, slot, leftover).is_err() {
                tell(host, player, "The scroll could not be bound.");
                return;
            }
            if give_player_stack(host, player, bound).is_err() {
                let _ = write_inventory_slot(host, player, slot, Some(original));
                tell(
                    host,
                    player,
                    "Your inventory is full. Free a slot before binding a stack of Bound Scrolls.",
                );
                return;
            }
            discover_for_player(uuid, stone.id);
            flush(host);
            tell_tr(
                host,
                player,
                "runestones.msg.bound",
                "The scroll is bound to %s.",
                vec![Text::literal(stone.name)],
            );
        }
        BindStackPlan::RefuseNoSpace => {
            tell(
                host,
                player,
                "Your inventory is full. Free a slot before binding a stack of Bound Scrolls.",
            );
        }
    }
}

fn inventory_has_bound_space(
    host: &dyn ServerHost,
    slots: &[(u32, mod_api::ItemStack)],
    held_slot: u32,
    stone_id: RunestoneId,
) -> bool {
    let occupied: Vec<u32> = slots.iter().map(|(index, _)| *index).collect();
    for slot in 0..36 {
        if slot == held_slot {
            continue;
        }
        if !occupied.contains(&slot) {
            return true;
        }
    }
    slots.iter().any(|(index, stack)| {
        if *index == held_slot || *index >= 36 {
            return false;
        }
        let same_item = stack.item().id(host) == ids::BOUND_SCROLL;
        let same_target = bound_id(stack) == Some(stone_id);
        slot_can_receive_bound(true, same_item && same_target, stack.count(), 16)
    })
}

pub fn on_server_msg(msg: ServerMsg, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|err| format!("{err:?}"))?;
    let host = cx.server_host().map_err(|err| format!("{err:?}"))?;
    match msg {
        ServerMsg::Travel { id } => {
            if id > 0 {
                let traveled = travel_to(host, player, RunestoneId::from_raw(id as u64), false);
                if traveled {
                    if let Some(hand_main) = take_travel_stone_hand(player.uuid()) {
                        wear_travel_stone(host, player, hand_main);
                    }
                    if let Some(to_client) = payloads::to_client() {
                        let _ = to_client.send(host, player, &ClientMsg::Close);
                    }
                }
            }
        }
        ServerMsg::Rename { id, name } => {
            if id > 0 {
                rename_owned(host, player, RunestoneId::from_raw(id as u64), &name);
                open_screen(host, player);
            }
        }
        ServerMsg::ToggleGlobal { id } => {
            if id > 0 {
                if !may_toggle_global(permission_of(host, player)) {
                    tell_tr(
                        host,
                        player,
                        "runestones.msg.forbidden",
                        "You cannot change that runestone.",
                        Vec::new(),
                    );
                } else {
                    toggle_global_owned(host, player, RunestoneId::from_raw(id as u64));
                }
                open_screen(host, player);
            }
        }
        ServerMsg::Close => {
            clear_travel_stone_hand(player.uuid());
        }
    }
    Ok(())
}

pub fn rename_owned(host: &mut dyn ServerHost, player: PlayerRef, id: RunestoneId, name: &str) {
    ensure_loaded(host);
    let key = player_key(player.uuid());
    let op = is_op(host, player);
    let result = session::with_world(|world| world.registry.rename(id, &key, op, name));
    match result {
        Some(Ok(())) => {
            let _ = session::with_world(|world| world.dirty = true);
            flush(host);
            tell_tr(
                host,
                player,
                "runestones.msg.renamed",
                "Renamed runestone to %s.",
                vec![Text::literal(name.to_string())],
            );
        }
        Some(Err(RenameError::Forbidden)) => {
            tell_tr(
                host,
                player,
                "runestones.msg.forbidden",
                "You cannot change that runestone.",
                Vec::new(),
            );
        }
        Some(Err(_)) => tell_tr(
            host,
            player,
            "runestones.msg.missing",
            "That runestone is gone.",
            Vec::new(),
        ),
        None => tell(host, player, "Runestones are unavailable right now."),
    }
}

pub fn toggle_global_owned(host: &mut dyn ServerHost, player: PlayerRef, id: RunestoneId) {
    ensure_loaded(host);
    if !may_toggle_global(permission_of(host, player)) {
        tell_tr(
            host,
            player,
            "runestones.msg.forbidden",
            "You cannot change that runestone.",
            Vec::new(),
        );
        return;
    }
    let result = session::with_world(|world| {
        let Some(stone) = world.registry.get(id) else {
            return Err(RenameError::NotFound);
        };
        let next = if stone.visibility == Visibility::Global {
            Visibility::Personal
        } else {
            Visibility::Global
        };
        world.registry.set_visibility(id, next)?;
        world.dirty = true;
        Ok(next)
    });
    match result {
        Some(Ok(visibility)) => {
            flush(host);
            tell_tr(
                host,
                player,
                "runestones.msg.global",
                "Runestone visibility set to %s.",
                vec![Text::literal(visibility.as_str())],
            );
        }
        Some(Err(RenameError::Forbidden)) => {
            tell_tr(
                host,
                player,
                "runestones.msg.forbidden",
                "You cannot change that runestone.",
                Vec::new(),
            );
        }
        _ => tell_tr(
            host,
            player,
            "runestones.msg.missing",
            "That runestone is gone.",
            Vec::new(),
        ),
    }
}

/// Mark a runestone discovered for a player. Used by activation and Bound Scroll binding.
pub fn discover_for_player(uuid: u128, id: RunestoneId) {
    let _ = session::with_world(|world| {
        world.player_mut(uuid).discover(id);
        world.dirty = true;
    });
}

pub fn hand_is_main(hand: Hand) -> bool {
    matches!(hand, Hand::Main)
}
