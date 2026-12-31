//! `/runestones` command tree.

use crate::game;
use crate::ids::player_key;
use crate::session;
use mod_api::{Command, CommandArgumentValue, Flow, RunModCommandEvent, ServerHost, Text};
use runestones_core::{Lookup, Visibility};

pub fn register(event: &mut mod_api::RegisterCommandsEvent<'_>) {
    event.commands.push(Command::new("runestones"));
    event.commands.push(Command::new("runestones list"));
    event
        .commands
        .push(Command::new("runestones tp <target:text>"));
    event
        .commands
        .push(Command::new("runestones rename <id:word> <new_name:text>"));
    event.commands.push(Command::op(
        "runestones global <id:word> <enabled:boolean>",
        2,
    ));
    event.commands.push(Command::op(
        "runestones global <enabled:boolean> <target:text>",
        2,
    ));
    event.commands.push(Command::new("runestones info"));
}

fn arg_string(event: &RunModCommandEvent<'_>, name: &str) -> Option<String> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::String(value)) => Some(value.clone()),
        Some(CommandArgumentValue::Boolean(value)) => Some(value.to_string()),
        _ => None,
    }
}

fn resolve_target(
    host: &dyn ServerHost,
    player: mod_api::PlayerRef,
    query: &str,
) -> Result<runestones_core::RunestoneId, &'static str> {
    let uuid = player.uuid();
    let key = player_key(uuid);
    let see_all = game::permission_of(host, player) >= 2;
    match session::with_world(|world| {
        let record = world
            .player(uuid)
            .cloned()
            .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()));
        world.registry.lookup_visible(query, &key, &record, see_all)
    }) {
        Some(Lookup::Found(id)) => Ok(id),
        Some(Lookup::Ambiguous) => {
            Err("Several runestones share that name. Use the id from /runestones list.")
        }
        _ => Err("That runestone is gone."),
    }
}

fn arg_bool(event: &RunModCommandEvent<'_>, name: &str) -> Option<bool> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::Boolean(value)) => Some(*value),
        Some(CommandArgumentValue::String(value)) => {
            Visibility::parse_bool_flag(value).map(|visibility| visibility == Visibility::Global)
        }
        _ => None,
    }
}

fn feedback(host: &mut dyn ServerHost, line: impl Into<String>) {
    let _ = host.commands().feedback(Text::literal(line.into()));
}

fn feedback_tr(host: &mut dyn ServerHost, key: &str, fallback: &str, args: Vec<Text>) {
    let _ = host
        .commands()
        .feedback(Text::translate_with_fallback(key, fallback, args));
}

pub fn run(host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
    if event.command.literals.first().map(String::as_str) != Some("runestones") {
        return Flow::Continue;
    }
    game::ensure_loaded(host);
    let sub = event.command.literals.get(1).map(String::as_str);
    match sub {
        None => feedback_tr(
            host,
            "runestones.cmd.help",
            "Runestones: list, tp, rename, global, info",
            Vec::new(),
        ),
        Some("list") => list(host, event),
        Some("tp") => tp(host, event),
        Some("rename") => rename(host, event),
        Some("global") => global(host, event),
        Some("info") => info(host, event),
        Some(_) => feedback_tr(
            host,
            "runestones.cmd.help",
            "Runestones: list, tp, rename, global, info",
            Vec::new(),
        ),
    }
    Flow::Cancel
}

fn require_player<'a>(
    host: &mut dyn ServerHost,
    event: &'a RunModCommandEvent<'a>,
) -> Option<mod_api::PlayerRef> {
    if let Some(player) = event.command.player() {
        return Some(player);
    }
    feedback(host, "This command needs a player.");
    None
}

fn list(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = require_player(host, event) else {
        return;
    };
    let uuid = player.uuid();
    let key = player_key(uuid);
    let lines = session::with_world(|world| {
        let record = world
            .player(uuid)
            .cloned()
            .unwrap_or_else(|| runestones_core::PlayerRecord::new(key.clone()));
        let visible = world.registry.visible_to(&key, &record);
        visible
            .into_iter()
            .map(|stone| {
                let dup =
                    if world
                        .registry
                        .name_is_duplicated_visible(&stone.name, &key, &record, false)
                    {
                        " (duplicate name)"
                    } else {
                        ""
                    };
                format!(
                    "#{} {}{} [{}; {}, {}, {}]",
                    stone.id.get(),
                    stone.name,
                    dup,
                    stone.dimension,
                    stone.pos.x,
                    stone.pos.y,
                    stone.pos.z
                )
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if lines.is_empty() {
        feedback_tr(
            host,
            "runestones.screen.empty",
            "No discovered runestones yet.",
            Vec::new(),
        );
        return;
    }
    for line in lines {
        feedback(host, line);
    }
}

fn tp(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = require_player(host, event) else {
        return;
    };
    let Some(target) = arg_string(event, "target") else {
        feedback(host, "Usage: /runestones tp <name_or_id>");
        return;
    };
    let id = match resolve_target(host, player, &target) {
        Ok(id) => id,
        Err(message) => {
            feedback(host, message);
            return;
        }
    };
    let bypass =
        game::permission_of(host, player) >= 2 || player.has_infinite_materials(host) == Some(true);
    let _ = game::travel_to(host, player, id, bypass);
}

fn rename(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = require_player(host, event) else {
        return;
    };
    let Some(id_raw) = arg_string(event, "id") else {
        feedback(host, "Usage: /runestones rename <id> <new_name>");
        return;
    };
    let Some(name) = arg_string(event, "new_name") else {
        feedback(host, "Usage: /runestones rename <id> <new_name>");
        return;
    };
    let id = match resolve_target(host, player, &id_raw) {
        Ok(id) => id,
        Err(message) => {
            feedback(host, message);
            return;
        }
    };
    game::rename_owned(host, player, id, &name);
}

fn global(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let Some(player) = require_player(host, event) else {
        return;
    };
    if game::permission_of(host, player) < 2 {
        feedback_tr(
            host,
            "runestones.msg.forbidden",
            "You cannot change that runestone.",
            Vec::new(),
        );
        return;
    }
    let id_raw = arg_string(event, "id").or_else(|| arg_string(event, "target"));
    let Some(id_raw) = id_raw else {
        feedback(host, "Usage: /runestones global <id> <true|false>");
        return;
    };
    let Some(enabled) = arg_bool(event, "enabled") else {
        feedback(host, "Usage: /runestones global <id> <true|false>");
        return;
    };
    let id = match resolve_target(host, player, &id_raw) {
        Ok(id) => id,
        Err(message) => {
            feedback(host, message);
            return;
        }
    };
    game::ensure_loaded(host);
    let result = session::with_world(|world| {
        world.registry.set_visibility(
            id,
            if enabled {
                Visibility::Global
            } else {
                Visibility::Personal
            },
        )
    });
    match result {
        Some(Ok(())) => {
            let _ = session::with_world(|world| world.dirty = true);
            game::flush(host);
            let mode = if enabled { "global" } else { "personal" };
            feedback_tr(
                host,
                "runestones.msg.global",
                "Runestone visibility set to %s.",
                vec![Text::literal(mode)],
            );
        }
        _ => feedback_tr(
            host,
            "runestones.msg.missing",
            "That runestone is gone.",
            Vec::new(),
        ),
    }
}

fn info(host: &mut dyn ServerHost, event: &RunModCommandEvent<'_>) {
    let stones = session::with_world(|world| world.registry.len()).unwrap_or(0);
    let discovered = event
        .command
        .player()
        .and_then(|player| {
            session::with_world(|world| {
                world
                    .player(player.uuid())
                    .map(|record| record.discovered_count())
                    .unwrap_or(0)
            })
        })
        .unwrap_or(0);
    let persist = session::with_world(|world| {
        format!(
            "{} ({})",
            if world.persist_ok {
                "ok"
            } else {
                "unavailable"
            },
            world.persist_note
        )
    })
    .unwrap_or_else(|| "unavailable".to_string());
    feedback(
        host,
        format!("Runestones: {stones} in world, {discovered} discovered, persistence {persist}"),
    );
}
