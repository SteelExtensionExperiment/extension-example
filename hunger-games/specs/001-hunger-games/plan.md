# Implementation Plan: Hunger Games extension

**Branch**: `ext/hunger-games` (not created) | **Date**: 2026-12-12 | **Status**: plan only, open items below

**Input**: "A hunger games extension. 2-4 maps uploaded as templates, each with 4 to unlimited spawn
points. A countdown before players can move, with a timer that can be changed at runtime. Chests on the
maps get a loot table, filled dynamically, so no two games are identical. Reuse arena-manager,
game-orchestrator, world-cloner and stats-visualizer and change them where needed."

Read before working on this: `AGENTS.md`, `specs/extensions-workflow.md`, `specs/extension-communication.md`
(services go down, hook actions come up, no cycles, emit actions after releasing locks).

## Summary

Hunger games is a **game type** run by the existing chain. Almost everything already exists:

| Need | Who does it | Change? |
| --- | --- | --- |
| Map templates in RAM, one clone per match | world-cloner | none: one `[[templates]]` entry per map |
| Queue, kit (empty survival kit), match request | game-orchestrator | **yes**: G1 (min/max players, fill wait) |
| Spawns, placing players, deaths, winner, lobby, cleanup | arena-manager | **yes**: A1-A5 below |
| Wins/losses board for `hungergames` | stats-visualizer | none required (O6) |
| Chest positions per map, loot tables, filling chests per match | **hunger-games (new)** | new crate |
| Pre-game countdown and freeze | arena-manager (A3) | generic, usable by every game type |

The new `hunger-games` extension stays small: it owns the chest list per map and the loot tables, and
when arena-manager reports that a match world is ready it sets a loot table and a fresh random seed on
every chest of that map. Vanilla's lazy container loot then generates the contents when a player opens
the chest (`RandomizableContainer` in `steel-core/src/block_entity/randomizable_container.rs`).

## Blockers

**B1 – Map format (resolved).** world-cloner loads Steel worlds (`STLR`, `.srg`) and Steel has no Anvil
reader (`specs/005-world-templates/research.md:39-46`). The user converts maps with their own converter
into Steel format; nothing to build here.

**B2 – Custom loot tables.** `LOOT_TABLES` is frozen with vanilla tables only
(`steel-core/src/loot/table_registry.rs:9-16`, TODO "Allow loot table customization"). The user is merging
loot-table work; this plan assumes an extension can register a typed table such as
`hungergames:chest/normal`. The exact registration API is unknown until merged: re-check then, do not guess.

**B3 – Host gap: setting a container's loot table from an extension.** The extension API has no call for
it (checked `steel-extension-api/src/worlds.rs`, `runtime/bindings.rs`, `fill.rs`). Proposed host spec
`008-container-loot` (next free number after 007):

```rust
// World<'_> (steel-extension-api/src/worlds.rs)
/// Sets pending loot on the randomizable container at `pos`; contents are generated when opened.
pub fn set_container_loot(&self, pos: BlockPos, table: Str<'_>, seed: i64) -> ApiResult<()>;
```

Host side: look up the block entity, require `RandomizableContainer`, call `set_loot_table(Some(SeededContainerLoot::new(table, seed)))`.
Errors: no block entity, not randomizable, unknown table. Must load the chunk or refuse if unloaded (decide in the spec).
Per extension rules the hunger-games stream records this gap and stops; the host stream builds it.

## Changes to existing extensions

A1-A5 are arena-manager tasks, G1 is a game-orchestrator task.

**G1 – Exact or min/max player count with a fill wait (game-orchestrator).** The user asked for this in
arena-manager, but arena-manager has no queue by design (its D7: it accepts or refuses a request, the
orchestrator queues and retries). The queue lives in `game-orchestrator/src/queues.rs` (`form` pops exactly
N today), so the rule goes there. Arena-manager only has to accept any count from min to max, which A2
(`slot_count() >= player_count`) already does.

`gametypes.toml` per game type:

```toml
[[game_types]]
name = "hungergames"
players = 24              # maximum (today: the exact count)
min_players = 4           # optional; absent = players, i.e. exact as today
fill_wait_seconds = 20    # optional, default 20; only used when min_players < players
```

Rules, evaluated on the tick:
- queue reaches `min_players` → wait timer starts; queued players are told
  ("<gametype> starts in 20 s, 4/24 players") and see the last 5 seconds counted down;
- queue reaches `players` (max) → match requested at once, timer dropped;
- timer ends → match requested with the oldest `min(queue, players)` players; later joiners keep waiting;
- queue falls below `min_players` during the wait → timer cancelled, players told;
- a player joining during the wait does not restart the timer;
- capacity rejection keeps today's behavior (held, retried every `retry_interval_ticks`), no new wait.

Commands: `/orchestrator gametype players <name> <max> [min]` and
`/orchestrator gametype wait <name> <seconds>` (`orchestrator.gametype`), both take effect at once and
are saved. `/orchestrator match` accepts min..max named players. `/queue` shows `n/max (min m)` and the
remaining wait. Validation: `2 <= min_players <= players`, `fill_wait_seconds > 0`.
Exact mode is `min_players` absent or equal to `players`: no wait, identical to today, so existing
`gametypes.toml` files keep working. No contract change (`StartRequest.players` is already a list).
Setup warning: `/orchestrator gametype players` warns when no arena of the game type has at least `max`
spawns (`Matches::can_host`).

**A1 – Template per arena (maps).** Today one template per game type (`store.rs` `GameTypeEntry.template`).
Add optional `template` on `Arena`; the arena's template wins, the game type's is the default. Allocator
(`allocator.rs:66`) matches worlds against the arena's effective template and clones it for `NewWorld`.
Command: `/arena template <gametype> <template> [arena]`. One map = one template = one arena.

**A2 – More spawns than players, random map.** Today `slot_count() == player_count` (`allocator.rs:76`).
Change to `slot_count() >= player_count`, pick a random candidate arena (stdlib `RandomState`, no new
crate, not vanilla-observable), and give players a random subset of the slots. Existing exact-size arenas
behave as before. The test `slot_count_must_equal_player_count` changes meaning: update it.

**A3 – Start countdown with freeze.** New per game type `start_countdown_seconds` in `arenas.toml`,
default 0 (= today's behavior), set at runtime by `/arena countdown <gametype> <seconds>` (permission
`arena.countdown`); takes effect for the next match, saved like other commands. State machine
(`matches.rs`): `Starting -(all placed)-> Countdown { remaining_ticks } -> Running`. During `Countdown`:
- title each second with the remaining seconds;
- `MoveEvent` that leaves the block is cancelled for the match's players (the event fires per block, so
  looking around is free); damage, block break and block place are cancelled for them;
- a quit or death counts as **Lost** and the match continues (not cancelled, unlike `Starting`); if one
  or zero players remain it ends as in `Running`.

In `MatchInfo` the new state is reported as `MatchState::Starting`, so `arena-manager:match/v1` keeps its
ABI. (Alternative: add `MatchState::Countdown`, a contract change needing approval, O4.)

**A4 – Fresh world per match, per game type.** An idle `Ready` world can be allocated again before
cleanup runs (cleanup every `CLEANUP_INTERVAL_TICKS`, `runtime.rs:297`). For hunger games that hands out a
looted, damaged map. New per game type flag `fresh_world` in `arenas.toml` (default `false` = today's
behavior), set by `/arena freshworld <gametype> <true|false>` (`arena.template`). For such a game type
every match gets a newly cloned world: the allocator never returns `Allocation::Existing`, and the world is
marked used on release so it is only removed, never reallocated. Other game types keep sharing worlds
(decided, O3). A new match therefore always starts with a clean map and gets a new loot roll through A5.

**A5 – Action when a match world is ready.** New hook action in `arena-manager-api` (additive, new tag,
existing types unchanged; approved, O8):

```rust
/// Emitted once when the arena world of a match is ready, before players are placed.
pub struct MatchPrepared { pub id: MatchId, pub game_type: ApiString, pub arena: ApiString, pub world: ApiString }
impl Action for MatchPrepared { const TAG: &'static str = "arena-manager:match_prepared/v1"; }
```

Emitted at `Preparing -> Starting`, after locks are released. 

## New extension: `hunger-games`

No contract crate (nobody consumes it). `soft_depends: ["arena-manager"]`; listens to `MatchPrepared`
(no dependency needed for listening).

### Data: `extensions/hunger-games/maps.toml` (written by commands)

```toml
[[maps]]
game_type = "hungergames"
arena = "forest"                         # arena-manager arena = one map
default_table = "hungergames:chest/normal"

[[maps.chests]]
x = 10
y = 64
z = -3
table = "hungergames:chest/center"       # optional, overrides default_table
```

Config `config.toml`: `scan_blocks_per_tick` (default chosen at implementation, bounded so a scan
never stalls a tick). No other keys.

### Commands (each with its own permission node)

| Command | Permission | Effect |
| --- | --- | --- |
| `/hg chests scan <gametype> <arena> <x1> <y1> <z1> <x2> <y2> <z2>` | `hungergames.setup` | Run inside a clone of the map. Scans the box over several ticks with `Server::block` + `block_key`, stores every `chest`, `trapped_chest` and `barrel` (the containers Steel's `RandomizableContainer` supports today). |
| `/hg chests list <gametype> <arena>` | `hungergames.setup` | Count and positions. |
| `/hg chests table <gametype> <arena> <table> [x y z]` | `hungergames.setup` | Default table of the map, or one chest's override. Validated against the loot registry (B2). |
| `/hg chests clear <gametype> <arena>` | `hungergames.setup` | Forget the chests of a map. |

### Runtime

1. `MatchPrepared` for a game type/arena in `maps.toml` → queue the work (handler only enqueues).
2. Next tick: for each chest `world.set_container_loot(pos, table, seed)` with a fresh random `i64` per
   chest (stdlib `RandomState`). Same table, different seed → different contents every game and every
   chest, which is what "not each map identical" needs. Log and continue on a per-chest error.
3. Template chests must be empty: lazy loot fills into the existing container. `scan` warns about
   non-empty chests if the host can tell (otherwise documented in the README).

### Loot tables

Defined by this extension once B2 lands: `hungergames:chest/normal` and `hungergames:chest/center`
(names are a proposal). Contents are game design, given by the user, not invented here.

## Setup flow (admin, once per map)

1. Convert the map to Steel format, copy it into `extensions/world-cloner/templates/<map>/`, add a
   `[[templates]]` entry.
2. `/orchestrator gametype create hungergames 24`, `/orchestrator gametype players hungergames 24 4` (G1), save an empty survival kit with `/orchestrator kit save`.
3. Per map: `/arena create hungergames <map>`, `/arena template hungergames <map> <map>` (A1),
   `/arena spawn set ...` for every pod, `/arena countdown hungergames 20` (A3),
   `/arena freshworld hungergames true` (A4).
4. Per map: `/worldcloner clone <map> setup:<map> new`, stand in it, `/hg chests scan hungergames <map> ...`.
5. Stats board: `/statsboard place hg hungergames`.

## Decisions

| # | Decision |
| --- | --- |
| O1 | Maps are converted to Steel format by the user's converter (B1 resolved). |
| O2 | Exact count or min..max per game type; when min is reached players get 20 s more (`fill_wait_seconds`, default 20) before the round starts (G1). |
| O3 | Only hunger games needs a new world per match: per game type flag `fresh_world` (A4). |
| O4 | Countdown is reported as `MatchState::Starting`; no ABI change (A3). |
| O5 | No chest refill during a match. Every match runs on a fresh clone (A4) with a new loot roll (A5). No border or deathmatch. |
| O6 | Stats board counts wins and losses only; stats-visualizer unchanged. |
| O7 | Dead players return to the lobby (arena-manager today). |
| O8 | A5 `MatchPrepared` approved as an additive change to `arena-manager-api`. |

Still open: B2 (loot-table registration API, after the user's merge) and B3 (host spec 008).

## Order

1. Host 008 container loot (B3) and the loot merge (B2) – host streams.
2. arena-manager A1, A2, A4 (independent), then A3, then A5. game-orchestrator G1 in parallel (needs A2
   for counts below the spawn count).
3. hunger-games: `maps.toml` + commands + scan (needs only existing API), then fill on `MatchPrepared`
   (needs B2, B3, A5).
4. Manual check: two maps, 4+ spawns each, 3 players queued: random map, countdown freezes, chests differ
   between two games of the same map, winner on the board.

## Testing

Unit tests beside the code, as in arena-manager: allocator (template per arena, `>=` slots, used worlds
skipped), state machine (countdown ticks, quit during countdown is a loss and the match goes on),
`maps.toml` validation. Orchestrator G1: timer starts at min, max forms at once, drop below min cancels,
late joiner does not reset, exact mode unchanged. hunger-games: scan box iteration split across ticks, table override resolution.
No tests restating constants.
