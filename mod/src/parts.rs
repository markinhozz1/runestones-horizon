//! Block and item parts for runestones and teleport items.

use crate::game::{self, hand_is_main};
use crate::ids::{self, is_runestone_block};
use crate::session;
use crate::state::PendingAction;
use mod_api::{
    BlockPart, Hand, HostSide, InteractionResult, ItemPart, OnBlockPlacedByEvent, ServerHost,
    UseItemEvent, UseOnEvent, UseWithoutItemEvent,
};

pub struct RunestoneBlock;

#[mod_api::horizon_part]
impl BlockPart for RunestoneBlock {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        if event.click.hand != Hand::Main {
            return None;
        }
        let Some(player) = host.player(event.click.player) else {
            return Some(InteractionResult::Fail);
        };
        game::activate_and_open(host, player, event.click.pos);
        Some(InteractionResult::SuccessServer)
    }
}

pub struct RunestoneItem;

#[mod_api::horizon_part]
impl ItemPart for RunestoneItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let block_id = event.state.block().id(host);
        if !is_runestone_block(&block_id) {
            return;
        }
        let owner = event.placer.map(|player| player.uuid()).unwrap_or(0);
        let dimension = event
            .placer
            .and_then(|player| player.dimension(host))
            .map(|id| id.to_string())
            .unwrap_or_else(|| host.dimension().to_string());
        let id = game::register_placed(host, &dimension, event.pos, owner, &block_id);
        if let (Some(_), Some(id)) = (event.placer, id) {
            session::queue(PendingAction::PromptRename { player: owner, id });
        }
    }
}

pub struct RecallScroll;

#[mod_api::horizon_part]
impl ItemPart for RecallScroll {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match host {
            HostSide::Client(_) => Some(InteractionResult::Success),
            HostSide::Server(_) => {
                session::queue(PendingAction::Recall {
                    player: event.player,
                    hand_main: hand_is_main(event.hand),
                });
                Some(InteractionResult::SuccessServer)
            }
        }
    }
}

pub struct BoundScroll;

#[mod_api::horizon_part]
impl ItemPart for BoundScroll {
    fn use_on(&self, host: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Client(_) => Some(InteractionResult::Success),
            HostSide::Server(server) => {
                game::ensure_loaded(server);
                let dimension = server
                    .player(event.player)
                    .map(|player| {
                        player
                            .dimension(server)
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| server.dimension().to_string())
                    })
                    .unwrap_or_else(|| server.dimension().to_string());
                let id = server
                    .level(&dimension)
                    .and_then(|level| level.block(server, event.pos))
                    .map(|key| key.id(server));
                if id.as_deref().is_some_and(is_runestone_block) {
                    session::queue(PendingAction::Bind {
                        player: event.player,
                        pos: event.pos,
                        hand_main: hand_is_main(event.hand),
                    });
                    Some(InteractionResult::SuccessServer)
                } else {
                    None
                }
            }
        }
    }

    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match host {
            HostSide::Client(_) => Some(InteractionResult::Success),
            HostSide::Server(_) => {
                session::queue(PendingAction::Bound {
                    player: event.player,
                    hand_main: hand_is_main(event.hand),
                });
                Some(InteractionResult::SuccessServer)
            }
        }
    }
}

pub struct TravelStone;

#[mod_api::horizon_part]
impl ItemPart for TravelStone {
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match host {
            HostSide::Client(_) => Some(InteractionResult::Success),
            HostSide::Server(_) => {
                session::queue(PendingAction::OpenTravel {
                    player: event.player,
                    hand_main: hand_is_main(event.hand),
                });
                Some(InteractionResult::SuccessServer)
            }
        }
    }
}

pub fn register(registrar: &mut dyn mod_api::Registrar) {
    for id in ids::RUNESTONE_BLOCKS {
        let block = registrar.block_key(id);
        registrar.block_part(block, RunestoneBlock);
        let item = registrar.item_key(id);
        registrar.item_part(item, RunestoneItem);
    }
    let recall = registrar.item_key(ids::RECALL_SCROLL);
    registrar.item_part(recall, RecallScroll);
    let bound = registrar.item_key(ids::BOUND_SCROLL);
    registrar.item_part(bound, BoundScroll);
    let travel = registrar.item_key(ids::TRAVEL_STONE);
    registrar.item_part(travel, TravelStone);
}
