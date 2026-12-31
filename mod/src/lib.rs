//! Runestones: original monument fast-travel for Horizon.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod commands;
mod game;
mod ids;
mod parts;
mod payloads;
mod session;
mod state;
mod store;
#[cfg(test)]
mod test_host;
mod ui;

use mod_api::{
    BreakBlockEvent, ClientHost, ClientTickPostEvent, ExplosionDetonateEvent, Flow, Hooks,
    LevelUnloadEvent, PlayerDestroyedBlockEvent, PlayerLoggedOutEvent, RegisterCommandsEvent,
    Registrar, RegistrationContext, RunModCommandEvent, ScreenCharTypedPreEvent,
    ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent, ServerHost,
    ServerStoppingEvent, ServerTickEvent, ServerTickPhase, WorldLifecycleEvent, WorldPhase,
};

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        parts::register(r);
        payloads::register(r);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        commands::register(event);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        commands::run(host, event)
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickEnd { world_running } = event.phase
            && world_running
        {
            game::ensure_loaded(host);
            game::process_pending(host);
        }
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _event: &mut ServerStoppingEvent) {
        game::flush(host);
    }

    fn world_lifecycle(&self, host: &mut dyn ServerHost, event: &mut WorldLifecycleEvent<'_>) {
        if matches!(
            event.phase,
            WorldPhase::WorldCloseFinal | WorldPhase::WorldCloseFailed
        ) {
            game::flush_and_clear(host);
        }
    }

    fn level_unload(&self, host: &mut dyn ServerHost, _event: &mut LevelUnloadEvent<'_>) {
        // Extra dimensions close after idle time while the save stays open.
        // Flush, and keep the world registry until the world itself closes.
        game::flush(host);
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        session::clear_player_pending(event.player);
        game::clear_travel_stone_hand(event.player);
    }

    fn explosion_detonate(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut ExplosionDetonateEvent<'_>,
    ) {
        if event.blocks.is_empty() {
            return;
        }
        // Protect registered runestones from blasts so monuments cannot turn into
        // orphan registry entries via explosions.
        event
            .blocks
            .retain(|pos| !game::is_registered_at(event.dimension, *pos));
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        let block_id = event.state.block().id(host);
        if ids::is_runestone_block(&block_id) {
            let dimension = host
                .players()
                .acting_player()
                .and_then(|player| player.dimension(host))
                .map(|id| id.to_string())
                .unwrap_or_else(|| host.dimension().to_string());
            game::remove_broken(host, &dimension, event.pos);
        }
        Flow::Continue
    }

    fn player_destroyed_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerDestroyedBlockEvent,
    ) {
        let block_id = event.state.block().id(host);
        if !ids::is_runestone_block(&block_id) {
            return;
        }
        let dimension = host
            .players()
            .acting_player()
            .and_then(|player| player.dimension(host))
            .map(|id| id.to_string())
            .unwrap_or_else(|| host.dimension().to_string());
        game::remove_broken(host, &dimension, event.pos);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        ui::flush_client_actions(host);
        ui::client_tick(host);
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        ui::render(host, event.draw, event.screen);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        ui::click(host, event.screen, event.button)
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        ui::key(host, event.key)
    }

    fn screen_char_typed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        ui::typed(host, event.c)
    }
}

#[cfg(test)]
mod tests;
