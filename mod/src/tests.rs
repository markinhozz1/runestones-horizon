//! FakeHost and in-memory persistence tests for the Horizon layer.

use crate::ids::{is_rune_shard, is_runestone_block, player_key};
use crate::session;
use crate::state::WorldState;
use crate::store::{MemoryStore, WorldStore, reset_test_store};
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{
    CommandArgument, CommandArgumentValue, CommandInvocation, CommandSource, Flow, Identifier,
    ItemStack, PermissionLevel, RunModCommandEvent, ServerHost,
};
use runestones_core::{Visibility, decode_world};
use std::sync::{Mutex, MutexGuard};

fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    match LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn reset() {
    session::clear_all();
    reset_test_store();
    crate::test_host::reset();
}

fn ensure_items(host: &mut FakeHost) {
    let Ok(bound) = Identifier::parse("runestones:bound_scroll") else {
        return;
    };
    if host.item_key(&bound).is_some() {
        return;
    }
    let mut ids = Vec::new();
    for raw in ["runestones:bound_scroll", "minecraft:paper"] {
        if let Ok(id) = Identifier::parse(raw) {
            ids.push(id);
        }
    }
    let _ = host.registries.resolve_items(ids);
}

fn make_stack(host: &FakeHost, id: &str, count: u32) -> Option<ItemStack> {
    let parsed = Identifier::parse(id).ok()?;
    let key = host.item_key(&parsed)?;
    ItemStack::new(key, count)
}

fn join_player(host: &mut FakeHost, uuid: u128) -> Option<mod_api::PlayerRef> {
    let level = host.level.level();
    host.players.join(uuid, uuid as u32, level);
    let server: &dyn ServerHost = host;
    server.player(uuid)
}

fn knows(uuid: u128, id: runestones_core::RunestoneId) -> bool {
    session::with_world(|world| world.player(uuid).is_some_and(|record| record.knows(id)))
        .unwrap_or(false)
}

fn feedback_text(host: &FakeHost) -> String {
    host.commands
        .feedback
        .iter()
        .map(|line| format!("{line:?}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_command(
    host: &mut FakeHost,
    literals: &[&str],
    arguments: Vec<CommandArgument>,
    player: Option<mod_api::PlayerRef>,
) -> Flow {
    let mut invocation = CommandInvocation::new(
        literals.iter().map(|word| (*word).to_string()).collect(),
        arguments,
        host.level.level().dimension(),
        [0.0, 64.0, 0.0],
    );
    if let Some(player) = player {
        invocation = invocation.with_player(player);
    }
    let source = CommandSource::Console {
        permission: PermissionLevel::from_level(4),
    };
    let mut event = RunModCommandEvent {
        source: &source,
        command: &invocation,
        cancelled: false,
    };
    crate::commands::run(host, &mut event)
}

#[test]
fn memory_store_round_trip() {
    let store = MemoryStore::new();
    assert_eq!(store.read().ok(), Some(None));
    assert!(store.write(b"RUNESTONES 1\n").is_ok());
    assert_eq!(
        store.read().ok().flatten().as_deref(),
        Some(b"RUNESTONES 1\n".as_slice())
    );
}

#[test]
fn world_state_loads_and_clears() {
    let mut world = WorldState::default();
    world.load_empty("new world");
    let id = world.registry.register(
        "minecraft:overworld",
        runestones_core::BlockPos::new(4, 70, 4),
        "owner",
        "runestones:stone_runestone",
        Visibility::Personal,
    );
    world.player_mut(7).discover(id);
    world.dirty = true;
    let encoded = world.encode();
    let decoded = decode_world(&encoded);
    assert!(!decoded.corrupt);
    assert_eq!(decoded.registry.len(), 1);

    world.load_bytes(b"not a save");
    assert!(world.registry.is_empty());
    assert!(!world.persist_ok);
    assert!(!world.dirty);

    world.clear();
    assert!(!world.loaded);
    assert!(world.registry.is_empty());
}

#[test]
fn session_clear_drops_world_and_pending() {
    let _guard = test_lock();
    reset();
    let _ = session::with_world(|world| {
        world.load_empty("test");
        world.registry.register(
            "minecraft:overworld",
            runestones_core::BlockPos::new(0, 64, 0),
            "a",
            "runestones:mossy_runestone",
            Visibility::Global,
        );
    });
    session::queue(crate::state::PendingAction::Recall {
        player: 1,
        hand_main: true,
    });
    session::clear_all();
    let loaded = session::with_world(|world| world.loaded).unwrap_or(true);
    assert!(!loaded);
    assert!(session::take_pending().is_empty());
}

#[test]
fn fake_host_exposes_player_and_level() {
    let mut host = FakeHost::new();
    let level = host.level.level();
    host.players.join(42, 3, level);
    host.level.set_block([2, 65, 2], "minecraft:stone");
    let server: &dyn ServerHost = &host;
    let player = server.player(42);
    assert!(player.is_some());
    let Some(player) = player else {
        return;
    };
    assert_eq!(player.uuid(), 42);
    assert_eq!(
        player.dimension(server).map(|id| id.to_string()).as_deref(),
        Some("minecraft:overworld")
    );
    assert_eq!(player.has_infinite_materials(server), Some(false));
    assert_eq!(crate::ids::SAVE_FILE, "world.tsv");
}

#[test]
fn runestone_ids_and_player_keys() {
    assert!(is_runestone_block("runestones:deepslate_runestone"));
    assert!(!is_runestone_block("minecraft:stone_bricks"));
    assert!(is_rune_shard("runestones:rune_shard"));
    assert_eq!(player_key(1).len(), 32);
}

#[test]
fn command_help_literals_are_stable() {
    let mut commands = Vec::new();
    let mut event = mod_api::RegisterCommandsEvent {
        commands: &mut commands,
    };
    crate::commands::register(&mut event);
    let usages: Vec<_> = event
        .commands
        .iter()
        .map(|command| command.usage.as_str())
        .collect();
    assert!(usages.contains(&"runestones"));
    assert!(usages.contains(&"runestones list"));
    assert!(usages.contains(&"runestones tp <target:text>"));
    assert!(usages.contains(&"runestones global <id:word> <enabled:boolean>"));
    assert!(usages.contains(&"runestones global <enabled:boolean> <target:text>"));
}

#[test]
fn placed_runestone_registers_and_break_removes_it() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [8, 70, 8],
        99,
        "runestones:stone_runestone",
    );
    let count = session::with_world(|world| world.registry.len()).unwrap_or(0);
    assert_eq!(count, 1);
    crate::game::remove_broken(&mut host, "minecraft:overworld", [8, 70, 8]);
    let count = session::with_world(|world| world.registry.len()).unwrap_or(1);
    assert_eq!(count, 0);
    let saved = crate::store::test_store().read().ok().flatten();
    assert!(saved.is_some());
}

#[test]
fn fake_host_help_list_and_info_commands() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    let level = host.level.level();
    host.players.join(7, 1, level);
    let player = {
        let server: &dyn ServerHost = &host;
        server.player(7)
    };
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [1, 64, 1],
        7,
        "runestones:mossy_runestone",
    );
    let _ = session::with_world(|world| {
        if let Some(stone) = world.registry.find("1").cloned() {
            world.player_mut(7).discover(stone.id);
        }
    });

    assert_eq!(
        run_command(&mut host, &["runestones"], Vec::new(), player),
        Flow::Cancel
    );
    assert!(feedback_text(&host).contains("Runestones: list, tp, rename, global, info"));

    host.commands.feedback.clear();
    assert_eq!(
        run_command(&mut host, &["runestones", "list"], Vec::new(), player),
        Flow::Cancel
    );
    assert!(feedback_text(&host).contains("#1"));
    assert!(feedback_text(&host).contains("mossy") || feedback_text(&host).contains("Mossy"));

    host.commands.feedback.clear();
    assert_eq!(
        run_command(&mut host, &["runestones", "info"], Vec::new(), player),
        Flow::Cancel
    );
    assert!(feedback_text(&host).contains("1 in world"));

    host.commands.feedback.clear();
    assert_eq!(
        run_command(&mut host, &["runestones", "tp"], Vec::new(), player),
        Flow::Cancel
    );
    assert!(feedback_text(&host).contains("Usage: /runestones tp"));
}

#[test]
fn flush_and_clear_drops_session_after_save() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [3, 65, 3],
        1,
        "runestones:deepslate_runestone",
    );
    crate::game::flush_and_clear(&host);
    let loaded = session::with_world(|world| world.loaded).unwrap_or(true);
    assert!(!loaded);
    crate::game::ensure_loaded(&host);
    let count = session::with_world(|world| world.registry.len()).unwrap_or(0);
    assert_eq!(count, 1);
}

#[test]
fn travel_screen_pages_cover_the_eighth_runestone() {
    use runestones_core::{clamp_page, page_count, page_range};
    assert_eq!(page_count(8), 2);
    assert_eq!(page_range(1, 8), (7, 8));
    assert_eq!(clamp_page(3, 8), 1);
    assert_eq!(clamp_page(1, 4), 0);
}

#[test]
fn bound_scroll_stack_splits_or_refuses() {
    use runestones_core::{BindStackPlan, plan_bound_scroll_bind};
    assert_eq!(plan_bound_scroll_bind(1, false), BindStackPlan::InPlace);
    assert_eq!(
        plan_bound_scroll_bind(5, true),
        BindStackPlan::SplitOne { remaining: 4 }
    );
    assert_eq!(
        plan_bound_scroll_bind(5, false),
        BindStackPlan::RefuseNoSpace
    );
}

#[test]
fn corrupt_load_is_not_dirty_and_backup_keeps_bytes() {
    let _guard = test_lock();
    reset();
    let corrupt = b"not a runestones save\n";
    assert!(crate::store::test_store().write(corrupt).is_ok());
    let mut host = FakeHost::new();
    crate::game::ensure_loaded(&host);
    let dirty = session::with_world(|world| world.dirty).unwrap_or(true);
    assert!(!dirty);
    let backup = crate::store::test_store()
        .read_named_backup(crate::ids::SAVE_BACKUP)
        .ok()
        .flatten();
    assert_eq!(backup.as_deref(), Some(corrupt.as_slice()));
    let original = crate::store::test_store().read().ok().flatten();
    assert_eq!(original.as_deref(), Some(corrupt.as_slice()));
    crate::game::flush(&host);
    let original_after = crate::store::test_store().read().ok().flatten();
    assert_eq!(original_after.as_deref(), Some(corrupt.as_slice()));
    let _ = &mut host;
}

#[test]
fn hazardous_arrival_floors_are_rejected() {
    use runestones_core::{is_hazardous_block, is_safe_floor};
    for id in [
        "minecraft:lava",
        "minecraft:fire",
        "minecraft:soul_fire",
        "minecraft:cactus",
        "minecraft:magma_block",
        "minecraft:campfire",
        "minecraft:soul_campfire",
        "minecraft:powder_snow",
        "minecraft:sweet_berry_bush",
        "minecraft:wither_rose",
    ] {
        assert!(is_hazardous_block(id));
        assert!(!is_safe_floor(id));
    }
    assert!(is_safe_floor("minecraft:stone"));
}

#[test]
fn global_toggle_requires_op_level_two() {
    assert!(!crate::game::may_toggle_global(0));
    assert!(!crate::game::may_toggle_global(1));
    assert!(crate::game::may_toggle_global(2));
    assert!(crate::game::may_toggle_global(4));
}

#[test]
fn lookup_resolves_ids_prefixes_and_duplicate_names() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [1, 64, 1],
        7,
        "runestones:stone_runestone",
    );
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [4, 64, 4],
        8,
        "runestones:mossy_runestone",
    );
    let _ = session::with_world(|world| {
        let first = world.registry.find("1").map(|stone| stone.id);
        let second = world.registry.find("2").map(|stone| stone.id);
        if let (Some(a), Some(b)) = (first, second) {
            let _ = world.registry.rename(a, "owner", true, "Shared Camp");
            let _ = world.registry.rename(b, "owner", true, "Shared Camp");
        }
    });
    let lookup = session::with_world(|world| {
        (
            world.registry.lookup("1"),
            world.registry.lookup("Shared Camp"),
            world.registry.name_is_duplicated("Shared Camp"),
        )
    });
    let Some((by_id, by_name, duplicated)) = lookup else {
        return;
    };
    assert!(matches!(by_id, runestones_core::Lookup::Found(_)));
    assert_eq!(by_name, runestones_core::Lookup::Ambiguous);
    assert!(duplicated);

    let level = host.level.level();
    host.players.join(7, 1, level);
    let player = {
        let server: &dyn ServerHost = &host;
        server.player(7)
    };
    let _ = session::with_world(|world| {
        if let Some(stone) = world.registry.find("1").cloned() {
            world.player_mut(7).discover(stone.id);
        }
        if let Some(stone) = world.registry.find("2").cloned() {
            world.player_mut(7).discover(stone.id);
        }
    });
    host.commands.feedback.clear();
    assert_eq!(
        run_command(&mut host, &["runestones", "list"], Vec::new(), player),
        Flow::Cancel
    );
    let listed = feedback_text(&host);
    assert!(listed.contains("#1"));
    assert!(listed.contains("#2"));
    assert!(listed.contains("duplicate name"));
}

#[test]
fn stranger_cannot_bind_another_players_personal_runestone() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    ensure_items(&mut host);
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [6, 70, 6],
        11,
        "runestones:deepslate_runestone",
    );
    let Some(player) = join_player(&mut host, 22) else {
        return;
    };
    let Some(held) = make_stack(&host, "runestones:bound_scroll", 1) else {
        return;
    };
    crate::test_host::set_slot(22, 0, Some(held.clone()));
    crate::game::bind_scroll(&mut host, player, [6, 70, 6], true);
    let id = session::with_world(|world| world.registry.find("1").map(|stone| stone.id)).flatten();
    let Some(id) = id else {
        return;
    };
    assert!(!knows(22, id));
    let after = crate::test_host::slot(22, 0);
    assert_eq!(after.as_ref().map(ItemStack::count), Some(1));
    assert_eq!(after, Some(held));
    assert!(
        crate::test_host::tells(22)
            .iter()
            .any(|line| line.contains("have not discovered"))
    );
}

#[test]
fn full_inventory_bind_does_not_discover_or_mutate_stack() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    ensure_items(&mut host);
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [2, 64, 2],
        7,
        "runestones:stone_runestone",
    );
    let Some(player) = join_player(&mut host, 7) else {
        return;
    };
    let Some(held) = make_stack(&host, "runestones:bound_scroll", 5) else {
        return;
    };
    let Some(filler) = make_stack(&host, "minecraft:paper", 1) else {
        return;
    };
    crate::test_host::set_slot(7, 0, Some(held.clone()));
    for slot in 1..36 {
        crate::test_host::set_slot(7, slot, Some(filler.clone()));
    }
    crate::game::bind_scroll(&mut host, player, [2, 64, 2], true);
    let id = session::with_world(|world| world.registry.find("1").map(|stone| stone.id)).flatten();
    let Some(id) = id else {
        return;
    };
    assert!(!knows(7, id));
    assert_eq!(crate::test_host::slot(7, 0), Some(held));
    assert!(
        crate::test_host::tells(7)
            .iter()
            .any(|line| line.contains("inventory is full"))
    );
}

#[test]
fn allowed_players_bind_and_discover_the_runestone() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    ensure_items(&mut host);

    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [1, 64, 1],
        7,
        "runestones:stone_runestone",
    );
    let Some(owner) = join_player(&mut host, 7) else {
        return;
    };
    let Some(scroll) = make_stack(&host, "runestones:bound_scroll", 1) else {
        return;
    };
    crate::test_host::set_slot(7, 0, Some(scroll));
    crate::game::bind_scroll(&mut host, owner, [1, 64, 1], true);
    let owner_id =
        session::with_world(|world| world.registry.find("1").map(|stone| stone.id)).flatten();
    let Some(owner_id) = owner_id else {
        return;
    };
    assert!(knows(7, owner_id));
    assert!(
        crate::test_host::slot(7, 0)
            .and_then(|stack| stack.components().cloned())
            .is_some()
    );

    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [3, 64, 3],
        8,
        "runestones:mossy_runestone",
    );
    let global_id =
        session::with_world(|world| world.registry.find("2").map(|stone| stone.id)).flatten();
    let Some(global_id) = global_id else {
        return;
    };
    let _ = session::with_world(|world| {
        let _ = world.registry.set_visibility(global_id, Visibility::Global);
    });
    let Some(stranger) = join_player(&mut host, 9) else {
        return;
    };
    let Some(scroll) = make_stack(&host, "runestones:bound_scroll", 1) else {
        return;
    };
    crate::test_host::set_slot(9, 0, Some(scroll));
    crate::game::bind_scroll(&mut host, stranger, [3, 64, 3], true);
    assert!(knows(9, global_id));

    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [5, 64, 5],
        8,
        "runestones:deepslate_runestone",
    );
    let hidden_id =
        session::with_world(|world| world.registry.find("3").map(|stone| stone.id)).flatten();
    let Some(hidden_id) = hidden_id else {
        return;
    };
    let Some(op) = join_player(&mut host, 4) else {
        return;
    };
    crate::test_host::set_permission(4, 2);
    let Some(scroll) = make_stack(&host, "runestones:bound_scroll", 1) else {
        return;
    };
    crate::test_host::set_slot(4, 0, Some(scroll));
    crate::game::bind_scroll(&mut host, op, [5, 64, 5], true);
    assert!(knows(4, hidden_id));
}

#[test]
fn command_lookup_hides_undiscovered_personal_runestones() {
    let _guard = test_lock();
    reset();
    let mut host = FakeHost::new();
    crate::game::register_placed(
        &mut host,
        "minecraft:overworld",
        [9, 64, 9],
        11,
        "runestones:stone_runestone",
    );
    let Some(player) = join_player(&mut host, 22) else {
        return;
    };
    host.commands.feedback.clear();
    assert_eq!(
        run_command(
            &mut host,
            &["runestones", "tp"],
            vec![CommandArgument::new(
                "target".to_string(),
                CommandArgumentValue::String("1".to_string()),
            )],
            Some(player),
        ),
        Flow::Cancel
    );
    let hidden = feedback_text(&host);
    assert!(hidden.contains("gone"));
    assert!(!hidden.contains("have not discovered"));

    host.commands.feedback.clear();
    assert_eq!(
        run_command(
            &mut host,
            &["runestones", "tp"],
            vec![CommandArgument::new(
                "target".to_string(),
                CommandArgumentValue::String("Stone Runestone (9, 64, 9)".to_string()),
            )],
            Some(player),
        ),
        Flow::Cancel
    );
    assert!(feedback_text(&host).contains("gone"));
}

#[test]
fn corrupt_backup_keeps_an_existing_bak_and_writes_the_next_slot() {
    let _guard = test_lock();
    reset();
    let previous = b"older corrupt bytes\n";
    let current = b"newer corrupt save\n";
    assert!(
        crate::store::test_store()
            .write_named_backup(crate::ids::SAVE_BACKUP, previous)
            .is_ok()
    );
    assert!(crate::store::test_store().write(current).is_ok());
    let host = FakeHost::new();
    crate::game::ensure_loaded(&host);
    let dirty = session::with_world(|world| world.dirty).unwrap_or(true);
    assert!(!dirty);
    let first = crate::store::test_store()
        .read_named_backup(crate::ids::SAVE_BACKUP)
        .ok()
        .flatten();
    let second = crate::store::test_store()
        .read_named_backup("world.tsv.corrupt.bak.1")
        .ok()
        .flatten();
    assert_eq!(first.as_deref(), Some(previous.as_slice()));
    assert_eq!(second.as_deref(), Some(current.as_slice()));
    let original = crate::store::test_store().read().ok().flatten();
    assert_eq!(original.as_deref(), Some(current.as_slice()));
}

#[allow(dead_code)]
fn _command_arg() -> CommandArgumentValue {
    CommandArgumentValue::String("1".to_string())
}
