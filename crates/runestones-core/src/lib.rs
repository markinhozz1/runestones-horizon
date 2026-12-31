//! Pure, host-independent logic for the Runestones Horizon mod.

use std::collections::{BTreeMap, BTreeSet};

/// Maximum runestone display name length (in Unicode scalar values).
pub const MAX_NAME_LEN: usize = 32;

/// Number of runestones shown per page in the travel screen.
pub const PAGE_SIZE: usize = 7;

/// Maximum durability damage for the Travel Stone item (`data/runestones/horizon/item/travel_stone.json`).
pub const TRAVEL_STONE_MAX_DAMAGE: u32 = 64;

/// Default teleport cooldown in server ticks (5 seconds).
pub const TELEPORT_COOLDOWN_TICKS: u64 = 100;

/// Header magic line for the TSV world save format.
const SAVE_HEADER: &str = "RUNESTONES 1";

/// Unique identifier for a placed runestone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunestoneId(u64);

impl RunestoneId {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Integer block coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// Visibility of a runestone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Personal,
    Global,
}

impl Visibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Global => "global",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "personal" | "private" => Some(Self::Personal),
            "global" | "public" => Some(Self::Global),
            _ => None,
        }
    }

    pub fn parse_bool_flag(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "global" => Some(Self::Global),
            "false" | "0" | "no" | "off" | "personal" => Some(Self::Personal),
            _ => None,
        }
    }
}

/// One registered runestone monument in the world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runestone {
    pub id: RunestoneId,
    pub dimension: String,
    pub pos: BlockPos,
    pub owner: String,
    pub block_id: String,
    pub visibility: Visibility,
    pub name: String,
}

/// Errors returned when renaming or updating a runestone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameError {
    NotFound,
    Forbidden,
    Empty,
    TooLong,
}

/// Result of resolving a runestone by id or name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(RunestoneId),
    Ambiguous,
    NotFound,
}

/// Default human-readable name derived from block id and coordinates.
fn default_stone_name(block_id: &str, pos: BlockPos) -> String {
    let base = block_id.rsplit(':').next().unwrap_or(block_id);
    let mut words = Vec::new();
    for part in base.split('_') {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            let mut word = String::new();
            for ch in first.to_uppercase() {
                word.push(ch);
            }
            word.push_str(chars.as_str());
            words.push(word);
        }
    }
    let label = if words.is_empty() {
        "Runestone".to_string()
    } else {
        words.join(" ")
    };
    format!("{label} ({}, {}, {})", pos.x, pos.y, pos.z)
}

fn sanitize_name(name: &str) -> Result<String, RenameError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(RenameError::Empty);
    }
    if trimmed.chars().count() > MAX_NAME_LEN {
        return Err(RenameError::TooLong);
    }
    Ok(trimmed.to_string())
}

/// Check whether a player may access/bind a runestone.
///
/// Access is granted if the stone is global, owned by the player, already
/// discovered by the player, or if the player has operator permission >= 2.
pub fn may_access_runestone(
    visibility: Visibility,
    owner: &str,
    player_key: &str,
    discovered: bool,
    permission: u8,
) -> bool {
    visibility == Visibility::Global
        || owner == player_key
        || discovered
        || permission >= 2
}

/// World-level registry of all placed runestones.
#[derive(Clone, Debug, Default)]
pub struct WorldRegistry {
    stones: BTreeMap<RunestoneId, Runestone>,
    next_id: u64,
}

impl WorldRegistry {
    pub fn new() -> Self {
        Self {
            stones: BTreeMap::new(),
            next_id: 1,
        }
    }

    pub fn len(&self) -> usize {
        self.stones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stones.is_empty()
    }

    pub fn register(
        &mut self,
        dimension: &str,
        pos: BlockPos,
        owner: &str,
        block_id: &str,
        visibility: Visibility,
    ) -> RunestoneId {
        if let Some(existing) = self.at(dimension, pos) {
            return existing.id;
        }
        let id = RunestoneId::from_raw(self.next_id.max(1));
        self.next_id = id.get().saturating_add(1);
        let stone = Runestone {
            id,
            dimension: dimension.to_string(),
            pos,
            owner: owner.to_string(),
            block_id: block_id.to_string(),
            visibility,
            name: default_stone_name(block_id, pos),
        };
        self.stones.insert(id, stone);
        id
    }

    pub fn get(&self, id: RunestoneId) -> Option<&Runestone> {
        self.stones.get(&id)
    }

    pub fn at(&self, dimension: &str, pos: BlockPos) -> Option<&Runestone> {
        self.stones
            .values()
            .find(|stone| stone.dimension == dimension && stone.pos == pos)
    }

    pub fn remove(&mut self, id: RunestoneId) -> Option<Runestone> {
        self.stones.remove(&id)
    }

    pub fn remove_at(&mut self, dimension: &str, pos: BlockPos) -> Option<Runestone> {
        let id = self.at(dimension, pos)?.id;
        self.stones.remove(&id)
    }

    pub fn rename(
        &mut self,
        id: RunestoneId,
        actor_key: &str,
        is_op: bool,
        new_name: &str,
    ) -> Result<(), RenameError> {
        let stone = self.stones.get_mut(&id).ok_or(RenameError::NotFound)?;
        if stone.owner != actor_key && !is_op {
            return Err(RenameError::Forbidden);
        }
        stone.name = sanitize_name(new_name)?;
        Ok(())
    }

    pub fn set_visibility(
        &mut self,
        id: RunestoneId,
        visibility: Visibility,
    ) -> Result<(), RenameError> {
        let stone = self.stones.get_mut(&id).ok_or(RenameError::NotFound)?;
        stone.visibility = visibility;
        Ok(())
    }

    pub fn visible_to(&self, player_key: &str, record: &PlayerRecord) -> Vec<&Runestone> {
        self.stones
            .values()
            .filter(|stone| {
                stone.visibility == Visibility::Global
                    || stone.owner == player_key
                    || record.knows(stone.id)
            })
            .collect()
    }

    pub fn find(&self, query: &str) -> Option<&Runestone> {
        match self.lookup(query) {
            Lookup::Found(id) => self.stones.get(&id),
            _ => None,
        }
    }

    pub fn lookup(&self, query: &str) -> Lookup {
        let candidates: Vec<&Runestone> = self.stones.values().collect();
        lookup_in(&candidates, query)
    }

    pub fn lookup_visible(
        &self,
        query: &str,
        player_key: &str,
        record: &PlayerRecord,
        see_all: bool,
    ) -> Lookup {
        let candidates: Vec<&Runestone> = if see_all {
            self.stones.values().collect()
        } else {
            self.visible_to(player_key, record)
        };
        lookup_in(&candidates, query)
    }

    pub fn name_is_duplicated(&self, name: &str) -> bool {
        let target = name.trim().to_ascii_lowercase();
        let count = self
            .stones
            .values()
            .filter(|stone| stone.name.trim().to_ascii_lowercase() == target)
            .count();
        count > 1
    }

    pub fn name_is_duplicated_visible(
        &self,
        name: &str,
        player_key: &str,
        record: &PlayerRecord,
        see_all: bool,
    ) -> bool {
        let target = name.trim().to_ascii_lowercase();
        let count = if see_all {
            self.stones
                .values()
                .filter(|stone| stone.name.trim().to_ascii_lowercase() == target)
                .count()
        } else {
            self.visible_to(player_key, record)
                .into_iter()
                .filter(|stone| stone.name.trim().to_ascii_lowercase() == target)
                .count()
        };
        count > 1
    }
}

fn lookup_in(candidates: &[&Runestone], raw_query: &str) -> Lookup {
    let query = raw_query.trim().trim_start_matches('#');
    if query.is_empty() {
        return Lookup::NotFound;
    }
    if let Ok(raw_id) = query.parse::<u64>() {
        let target = RunestoneId::from_raw(raw_id);
        if candidates.iter().any(|stone| stone.id == target) {
            return Lookup::Found(target);
        }
    }
    let q_lower = query.to_ascii_lowercase();
    let exact: Vec<RunestoneId> = candidates
        .iter()
        .filter(|stone| stone.name.trim().to_ascii_lowercase() == q_lower)
        .map(|stone| stone.id)
        .collect();
    if exact.len() == 1 {
        return Lookup::Found(exact[0]);
    }
    if exact.len() > 1 {
        return Lookup::Ambiguous;
    }
    let prefix: Vec<RunestoneId> = candidates
        .iter()
        .filter(|stone| stone.name.trim().to_ascii_lowercase().starts_with(&q_lower))
        .map(|stone| stone.id)
        .collect();
    if prefix.len() == 1 {
        return Lookup::Found(prefix[0]);
    }
    if prefix.len() > 1 {
        return Lookup::Ambiguous;
    }
    Lookup::NotFound
}

/// Per-player discovery and home runestone state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRecord {
    pub key: String,
    discovered: BTreeSet<RunestoneId>,
    home: Option<RunestoneId>,
}

impl PlayerRecord {
    pub fn new(key: String) -> Self {
        Self {
            key,
            discovered: BTreeSet::new(),
            home: None,
        }
    }

    pub fn knows(&self, id: RunestoneId) -> bool {
        self.discovered.contains(&id)
    }

    pub fn discover(&mut self, id: RunestoneId) {
        self.discovered.insert(id);
        self.home = Some(id);
    }

    pub fn forget(&mut self, id: RunestoneId) {
        self.discovered.remove(&id);
        if self.home == Some(id) {
            self.home = self.discovered.iter().copied().next();
        }
    }

    pub fn home(&self) -> Option<RunestoneId> {
        self.home
    }

    pub fn discovered_count(&self) -> usize {
        self.discovered.len()
    }
}

/// Per-player teleport cooldown tracker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CooldownBook {
    last_used: BTreeMap<String, u64>,
}

impl CooldownBook {
    pub fn start(&mut self, player_key: &str, now_tick: u64) {
        self.last_used.insert(player_key.to_string(), now_tick);
    }

    pub fn remaining(&self, player_key: &str, now_tick: u64) -> u64 {
        let Some(&last) = self.last_used.get(player_key) else {
            return 0;
        };
        let elapsed = now_tick.saturating_sub(last);
        TELEPORT_COOLDOWN_TICKS.saturating_sub(elapsed)
    }
}

/// Decoded world persistence snapshot.
#[derive(Clone, Debug)]
pub struct DecodedWorld {
    pub registry: WorldRegistry,
    pub players: Vec<PlayerRecord>,
    pub cooldowns: CooldownBook,
    pub corrupt: bool,
}

fn escape_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                't' => out.push('\t'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// Encode world state into the versioned TSV format.
pub fn encode_world(
    registry: &WorldRegistry,
    players: &[PlayerRecord],
    cooldowns: &CooldownBook,
) -> Vec<u8> {
    let mut out = String::new();
    out.push_str(SAVE_HEADER);
    out.push('\n');
    out.push_str(&format!("N\t{}\n", registry.next_id.max(1)));
    for stone in registry.stones.values() {
        out.push_str(&format!(
            "S\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            stone.id.get(),
            escape_field(&stone.dimension),
            stone.pos.x,
            stone.pos.y,
            stone.pos.z,
            escape_field(&stone.owner),
            escape_field(&stone.block_id),
            stone.visibility.as_str(),
            escape_field(&stone.name),
        ));
    }
    for player in players {
        let home = player.home.map(RunestoneId::get).unwrap_or(0);
        let ids: Vec<String> = player
            .discovered
            .iter()
            .map(|id| id.get().to_string())
            .collect();
        out.push_str(&format!(
            "P\t{}\t{}\t{}\n",
            escape_field(&player.key),
            home,
            ids.join(","),
        ));
    }
    for (key, tick) in &cooldowns.last_used {
        out.push_str(&format!("C\t{}\t{}\n", escape_field(key), tick));
    }
    out.into_bytes()
}

fn corrupt_world() -> DecodedWorld {
    DecodedWorld {
        registry: WorldRegistry::new(),
        players: Vec::new(),
        cooldowns: CooldownBook::default(),
        corrupt: true,
    }
}

/// Decode world state from bytes produced by [`encode_world`].
pub fn decode_world(bytes: &[u8]) -> DecodedWorld {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return corrupt_world();
    };
    let mut lines = text.lines();
    if lines.next() != Some(SAVE_HEADER) {
        return corrupt_world();
    }
    let mut registry = WorldRegistry::new();
    let mut players = Vec::new();
    let mut cooldowns = CooldownBook::default();
    let mut max_id = 0u64;

    for line in lines {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        match parts.first().copied() {
            Some("N") if parts.len() == 2 => {
                let Ok(next) = parts[1].parse::<u64>() else {
                    return corrupt_world();
                };
                registry.next_id = registry.next_id.max(next);
            }
            Some("S") if parts.len() == 10 => {
                let Ok(raw_id) = parts[1].parse::<u64>() else {
                    return corrupt_world();
                };
                let (Some(dimension), Ok(x), Ok(y), Ok(z), Some(owner), Some(block_id), Some(vis), Some(name)) = (
                    unescape_field(parts[2]),
                    parts[3].parse::<i32>(),
                    parts[4].parse::<i32>(),
                    parts[5].parse::<i32>(),
                    unescape_field(parts[6]),
                    unescape_field(parts[7]),
                    Visibility::parse(parts[8]),
                    unescape_field(parts[9]),
                ) else {
                    return corrupt_world();
                };
                let id = RunestoneId::from_raw(raw_id);
                max_id = max_id.max(raw_id);
                registry.stones.insert(
                    id,
                    Runestone {
                        id,
                        dimension,
                        pos: BlockPos::new(x, y, z),
                        owner,
                        block_id,
                        visibility: vis,
                        name,
                    },
                );
            }
            Some("P") if parts.len() == 4 => {
                let (Some(key), Ok(home_raw)) = (unescape_field(parts[1]), parts[2].parse::<u64>())
                else {
                    return corrupt_world();
                };
                let mut record = PlayerRecord::new(key);
                if !parts[3].is_empty() {
                    for raw in parts[3].split(',') {
                        let Ok(id_val) = raw.parse::<u64>() else {
                            return corrupt_world();
                        };
                        if id_val > 0 {
                            record.discovered.insert(RunestoneId::from_raw(id_val));
                        }
                    }
                }
                if home_raw > 0 {
                    record.home = Some(RunestoneId::from_raw(home_raw));
                }
                players.push(record);
            }
            Some("C") if parts.len() == 3 => {
                let (Some(key), Ok(tick)) = (unescape_field(parts[1]), parts[2].parse::<u64>())
                else {
                    return corrupt_world();
                };
                cooldowns.last_used.insert(key, tick);
            }
            _ => return corrupt_world(),
        }
    }

    if max_id >= registry.next_id {
        registry.next_id = max_id.saturating_add(1);
    }
    DecodedWorld {
        registry,
        players,
        cooldowns,
        corrupt: false,
    }
}

/// Inputs for computing teleport XP cost.
#[derive(Clone, Copy, Debug)]
pub struct CostInput<'a> {
    pub from_dimension: &'a str,
    pub from: BlockPos,
    pub to_dimension: &'a str,
    pub to: BlockPos,
    pub creative: bool,
}

/// Compute XP point cost for teleporting between two positions.
pub fn xp_cost(input: CostInput<'_>) -> u32 {
    if input.creative {
        return 0;
    }
    if input.from_dimension != input.to_dimension {
        return 25;
    }
    let dx = (input.from.x as i64) - (input.to.x as i64);
    let dy = (input.from.y as i64) - (input.to.y as i64);
    let dz = (input.from.z as i64) - (input.to.z as i64);
    let dist_sq = dx.saturating_mul(dx) + dy.saturating_mul(dy) + dz.saturating_mul(dz);
    let dist = (dist_sq as f64).sqrt();
    if dist <= 16.0 {
        0
    } else {
        ((dist / 100.0).ceil() as u32).clamp(1, 30)
    }
}

/// Request data evaluated by [`decide_teleport`].
#[derive(Clone, Copy, Debug)]
pub struct TeleportRequest<'a> {
    pub registry: &'a WorldRegistry,
    pub player: &'a PlayerRecord,
    pub target: RunestoneId,
    pub from_dimension: &'a str,
    pub from: BlockPos,
    pub xp_points: u32,
    pub creative: bool,
    pub bypass_rules: bool,
    pub now_tick: u64,
    pub cooldowns: &'a CooldownBook,
    pub player_key: &'a str,
    pub target_block_present: bool,
    pub arrival_safe: bool,
}

/// Reason a teleport request was denied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportDeny {
    UnknownTarget,
    TargetMissing,
    NotDiscovered,
    Cooldown { remaining_ticks: u64 },
    InsufficientXp { needed: u32, available: u32 },
    UnsafeArrival,
}

/// Decision returned by [`decide_teleport`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportDecision {
    Allow { xp_cost: u32 },
    Deny(TeleportDeny),
}

/// Validate a teleport request against visibility, cooldown, XP, and arrival safety.
pub fn decide_teleport(req: TeleportRequest<'_>) -> TeleportDecision {
    let Some(stone) = req.registry.get(req.target) else {
        return TeleportDecision::Deny(TeleportDeny::UnknownTarget);
    };
    if !req.target_block_present {
        return TeleportDecision::Deny(TeleportDeny::TargetMissing);
    }
    if !req.bypass_rules {
        let allowed = stone.visibility == Visibility::Global
            || stone.owner == req.player_key
            || req.player.knows(stone.id);
        if !allowed {
            return TeleportDecision::Deny(TeleportDeny::NotDiscovered);
        }
        let remaining = req.cooldowns.remaining(req.player_key, req.now_tick);
        if remaining > 0 {
            return TeleportDecision::Deny(TeleportDeny::Cooldown {
                remaining_ticks: remaining,
            });
        }
    }
    if !req.arrival_safe {
        return TeleportDecision::Deny(TeleportDeny::UnsafeArrival);
    }
    let cost = if req.bypass_rules {
        0
    } else {
        xp_cost(CostInput {
            from_dimension: req.from_dimension,
            from: req.from,
            to_dimension: &stone.dimension,
            to: stone.pos,
            creative: req.creative,
        })
    };
    if req.xp_points < cost {
        return TeleportDecision::Deny(TeleportDeny::InsufficientXp {
            needed: cost,
            available: req.xp_points,
        });
    }
    TeleportDecision::Allow { xp_cost: cost }
}

/// Floating-point arrival coordinates returned when a destination dimension is unloaded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrivalPos {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Arrival coordinate helper.
pub struct Arrival;

impl Arrival {
    /// Candidate integer feet blocks around a runestone monument.
    pub fn candidates(stone: BlockPos) -> Vec<BlockPos> {
        vec![
            BlockPos::new(stone.x, stone.y, stone.z + 1),
            BlockPos::new(stone.x, stone.y, stone.z - 1),
            BlockPos::new(stone.x + 1, stone.y, stone.z),
            BlockPos::new(stone.x - 1, stone.y, stone.z),
            BlockPos::new(stone.x + 1, stone.y, stone.z + 1),
            BlockPos::new(stone.x - 1, stone.y, stone.z + 1),
            BlockPos::new(stone.x + 1, stone.y, stone.z - 1),
            BlockPos::new(stone.x - 1, stone.y, stone.z - 1),
            BlockPos::new(stone.x, stone.y + 1, stone.z + 1),
            BlockPos::new(stone.x, stone.y + 1, stone.z - 1),
        ]
    }

    /// Fallback arrival position directly south of the stone.
    pub fn in_front_of(stone: BlockPos) -> ArrivalPos {
        ArrivalPos {
            x: stone.x as f64 + 0.5,
            y: stone.y as f64,
            z: stone.z as f64 + 1.5,
        }
    }
}

/// Returns `true` if a block id is dangerous to stand on.
pub fn is_hazardous_block(block_id: &str) -> bool {
    matches!(
        block_id,
        "minecraft:lava"
            | "minecraft:fire"
            | "minecraft:soul_fire"
            | "minecraft:cactus"
            | "minecraft:magma_block"
            | "minecraft:campfire"
            | "minecraft:soul_campfire"
            | "minecraft:powder_snow"
            | "minecraft:sweet_berry_bush"
            | "minecraft:wither_rose"
    )
}

/// Returns `true` if a block id can safely support a teleporting player.
pub fn is_safe_floor(block_id: &str) -> bool {
    !matches!(
        block_id,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:water"
            | "minecraft:bubble_column"
    ) && !is_hazardous_block(block_id)
}

/// Outcome of using a consumable scroll or durable Travel Stone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemUseResult {
    Kept,
    Consumed,
    Damaged { damage: u32, broken: bool },
}

/// Consume one scroll from a stack unless the player is in creative mode.
pub fn consume_scroll(count: u32, creative: bool) -> ItemUseResult {
    if creative || count == 0 {
        ItemUseResult::Kept
    } else {
        ItemUseResult::Consumed
    }
}

/// Apply one durability wear step to a Travel Stone unless the player is in creative mode.
pub fn apply_travel_stone_use(damage: u32, creative: bool) -> ItemUseResult {
    if creative {
        return ItemUseResult::Kept;
    }
    let next = damage.saturating_add(1);
    ItemUseResult::Damaged {
        damage: next,
        broken: next >= TRAVEL_STONE_MAX_DAMAGE,
    }
}

/// How to update the held stack when binding a Bound Scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindStackPlan {
    Missing,
    InPlace,
    SplitOne { remaining: u32 },
    RefuseNoSpace,
}

/// Plan whether a Bound Scroll bind edits the stack in place, splits off one, or refuses.
pub fn plan_bound_scroll_bind(count: u32, has_space: bool) -> BindStackPlan {
    match count {
        0 => BindStackPlan::Missing,
        1 => BindStackPlan::InPlace,
        _ if has_space => BindStackPlan::SplitOne {
            remaining: count.saturating_sub(1),
        },
        _ => BindStackPlan::RefuseNoSpace,
    }
}

/// Check whether an occupied inventory slot can accept one more bound scroll of the same target.
pub fn slot_can_receive_bound(
    is_occupied: bool,
    matches_target: bool,
    count: u32,
    max_stack: u32,
) -> bool {
    !is_occupied || (matches_target && count < max_stack)
}

/// Number of pages required for `total` items at [`PAGE_SIZE`] per page (at least 1).
pub fn page_count(total: usize) -> usize {
    if total == 0 {
        1
    } else {
        total.div_ceil(PAGE_SIZE)
    }
}

/// Clamp `page` to valid range `0..page_count(total)`.
pub fn clamp_page(page: usize, total: usize) -> usize {
    page.min(page_count(total).saturating_sub(1))
}

/// Half-open index range `(start, end)` of items displayed on `page`.
pub fn page_range(page: usize, total: usize) -> (usize, usize) {
    let clamped = clamp_page(page, total);
    let start = clamped.saturating_mul(PAGE_SIZE).min(total);
    let end = start.saturating_add(PAGE_SIZE).min(total);
    (start, end)
}

/// Clamp `selected` so it lies within the current page's visible slice.
pub fn clamp_selected(selected: usize, page: usize, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    let (start, end) = page_range(page, total);
    if start >= end {
        return 0;
    }
    selected.clamp(start, end.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_register_rename_and_visibility() {
        let mut reg = WorldRegistry::new();
        let id = reg.register(
            "minecraft:overworld",
            BlockPos::new(10, 64, -5),
            "owner",
            "runestones:stone_runestone",
            Visibility::Personal,
        );
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.rename(id, "other", false, "Nope"), Err(RenameError::Forbidden));
        assert_eq!(reg.rename(id, "owner", false, "  "), Err(RenameError::Empty));
        assert_eq!(
            reg.rename(id, "owner", false, "Spawn Gate"),
            Ok(())
        );
        assert_eq!(reg.rename(id, "other", true, "OP Gate"), Ok(()));
        assert_eq!(reg.set_visibility(id, Visibility::Global), Ok(()));
        assert_eq!(reg.get(id).map(|s| s.name.as_str()), Some("OP Gate"));
    }

    #[test]
    fn encode_decode_round_trip_and_corrupt() {
        let mut reg = WorldRegistry::new();
        let id = reg.register(
            "minecraft:overworld",
            BlockPos::new(1, 2, 3),
            "alice",
            "runestones:mossy_runestone",
            Visibility::Global,
        );
        let _ = reg.rename(id, "alice", false, "Mossy\tCamp\\1");
        let mut p = PlayerRecord::new("alice".to_string());
        p.discover(id);
        let mut cd = CooldownBook::default();
        cd.start("alice", 42);
        let bytes = encode_world(&reg, &[p], &cd);
        let decoded = decode_world(&bytes);
        assert!(!decoded.corrupt);
        assert_eq!(decoded.registry.len(), 1);
        assert_eq!(
            decoded.registry.get(id).map(|s| s.name.as_str()),
            Some("Mossy\tCamp\\1")
        );
        assert_eq!(decoded.players.len(), 1);
        assert!(decoded.players[0].knows(id));
        assert_eq!(decoded.cooldowns.remaining("alice", 42), TELEPORT_COOLDOWN_TICKS);
        assert!(decode_world(b"garbage").corrupt);
    }

    #[test]
    fn pagination_and_selection_clamp() {
        assert_eq!(page_count(0), 1);
        assert_eq!(page_count(7), 1);
        assert_eq!(page_count(8), 2);
        assert_eq!(page_range(1, 8), (7, 8));
        assert_eq!(clamp_page(5, 8), 1);
        assert_eq!(clamp_selected(0, 1, 8), 7);
    }

    #[test]
    fn travel_stone_wear_and_scroll_consume() {
        assert_eq!(
            apply_travel_stone_use(0, true),
            ItemUseResult::Kept
        );
        assert_eq!(
            apply_travel_stone_use(62, false),
            ItemUseResult::Damaged {
                damage: 63,
                broken: false
            }
        );
        assert_eq!(
            apply_travel_stone_use(63, false),
            ItemUseResult::Damaged {
                damage: 64,
                broken: true
            }
        );
        assert_eq!(consume_scroll(1, true), ItemUseResult::Kept);
        assert_eq!(consume_scroll(1, false), ItemUseResult::Consumed);
    }

    #[test]
    fn xp_cost_and_decisions() {
        let mut reg = WorldRegistry::new();
        let id = reg.register(
            "minecraft:overworld",
            BlockPos::new(100, 64, 0),
            "owner",
            "runestones:stone_runestone",
            Visibility::Personal,
        );
        let player = PlayerRecord::new("stranger".to_string());
        let cd = CooldownBook::default();
        assert_eq!(
            decide_teleport(TeleportRequest {
                registry: &reg,
                player: &player,
                target: id,
                from_dimension: "minecraft:overworld",
                from: BlockPos::new(0, 64, 0),
                xp_points: 100,
                creative: false,
                bypass_rules: false,
                now_tick: 0,
                cooldowns: &cd,
                player_key: "stranger",
                target_block_present: true,
                arrival_safe: true,
            }),
            TeleportDecision::Deny(TeleportDeny::NotDiscovered)
        );
        assert_eq!(
            xp_cost(CostInput {
                from_dimension: "minecraft:overworld",
                from: BlockPos::new(0, 64, 0),
                to_dimension: "minecraft:the_nether",
                to: BlockPos::new(0, 64, 0),
                creative: false,
            }),
            25
        );
    }
}
