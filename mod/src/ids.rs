//! Stable identifiers for Runestones content.

pub const MOD_ID: &str = "runestones";

pub const STONE_RUNESTONE: &str = "runestones:stone_runestone";
pub const MOSSY_RUNESTONE: &str = "runestones:mossy_runestone";
pub const DEEPSLATE_RUNESTONE: &str = "runestones:deepslate_runestone";
#[cfg_attr(not(test), allow(dead_code))]
pub const RUNE_SHARD: &str = "runestones:rune_shard";
pub const RECALL_SCROLL: &str = "runestones:recall_scroll";
pub const BOUND_SCROLL: &str = "runestones:bound_scroll";
pub const TRAVEL_STONE: &str = "runestones:travel_stone";

pub const RUNESTONE_BLOCKS: [&str; 3] = [STONE_RUNESTONE, MOSSY_RUNESTONE, DEEPSLATE_RUNESTONE];

#[cfg_attr(test, allow(dead_code))]
pub const SAVE_FILE: &str = "world.tsv";
#[cfg_attr(test, allow(dead_code))]
pub const SAVE_BACKUP: &str = "world.tsv.corrupt.bak";
pub const SAVE_BACKUP_LIMIT: u32 = 256;
pub const PAYLOAD_OPEN: &str = "runestones:open";
pub const PAYLOAD_ACTION: &str = "runestones:action";
pub const PAYLOAD_VERSION: &str = "2";

pub const CUSTOM_DATA: &str = "minecraft:custom_data";
pub const BOUND_ID_KEY: &str = "runestone_id";

pub fn is_runestone_block(id: &str) -> bool {
    RUNESTONE_BLOCKS.contains(&id)
}

#[cfg(test)]
pub fn is_rune_shard(id: &str) -> bool {
    id == RUNE_SHARD
}

pub fn player_key(uuid: u128) -> String {
    format!("{uuid:032x}")
}
