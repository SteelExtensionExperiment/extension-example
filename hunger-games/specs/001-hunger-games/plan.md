# Implementation Plan: Hunger Games extension

**Branch**: `ext/hunger-games` (not created) | **Date**: 2026-12-12, revised 2026-12-14 (Steel loot tables, assigned at setup) | **Status**: hunger-games extension complete 2026-12-16 (see "Implementation status")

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
| Spawns, placing players, deaths, winner, lobby, cleanup | arena-manager | **yes**: A1-A4 below |
| Wins/losses board for `hungergames` | stats-visualizer | none required (O6) |
| Extensions register new loot tables and extend existing ones; get/set a chest's loot table | **host** | **yes**: spec 008 (B2, B3) |
| Hunger-games loot tables, setup commands to find chests and assign tables | **hunger-games (new)** | new crate |
| Pre-game countdown and freeze | arena-manager (A3) | generic, usable by every game type |

Chest loot works exactly like vanilla structure chests. During map setup the admin assigns a loot table to
every chest with `/hg chests ...`; the chest stores it (`LootTable`, seed 0) and the map is saved and copied
into the template folder. Every match clones the template (A4), and a chest rolls its contents the first
time a player opens it (`RandomizableContainer::unpack_loot_table`,
`steel-core/src/block_entity/randomizable_container.rs`). Seed 0 draws from the world's live loot random,
which every world seeds with `rand::random()` (`steel-core/src/world/mod.rs:488`), so the same chest gets
different contents in every match. The extension does no work while a match runs.

## Blockers

**B1 – Map format (resolved).** world-cloner loads Steel worlds (`STLR`, `.srg`) and Steel has no Anvil
reader (`specs/005-world-templates/research.md:39-46`). The user converts maps with their own converter
into Steel format; nothing to build here.

**B2/B3 – Host spec `008-extension-loot` (approved 2026-12-14, `specs/008-extension-loot/`).** Loot works on master for
all vanilla tables; what is missing is for extensions: registering new tables, appending pools to any table
(`ContentRegistry::register_loot_table`, `add_loot_pools`, pre-init, restart to apply), and reading/setting a
chest's pending loot (`World::container_loot`, `set_container_loot`, loaded chunks only). Phase 1 supports
every kind the 58 vanilla chest tables use, with one shared runtime implementation per kind. Hunger games
depends on: registration with `random_sequence: None`, `loot_table` entries (chooser tables), and the two
`World` bindings. Per extension rules the hunger-games stream records this and stops; the host stream builds
spec 008.

**B4 – Vanilla source location (resolved).** The workspace targets `+mc26.3` (`Cargo.toml`). The repo's
`minecraft-src/` does not exist; the 26.3 source is at `~/minecraft/minecraft_26.3/` and is the reference
for spec 008. Checked there: seed 0 with a `random_sequence` uses the server's named sequence, otherwise
`level.getRandom()` (`LootContext.java:122-142`); `RandomizableContainer.unpackLootTable` fills with
`getLootTableSeed()` on open.

## Changes to existing extensions

A1-A4 are arena-manager tasks, G1 is a game-orchestrator task.

**G1 – Exact or min/max player count with a fill wait (game-orchestrator).** The user asked for this in
arena-manager, but arena-manager has no queue by design (its D7: it accepts or refuses a request, the
orchestrator queues and retries). The queue lives in `../../../../extensions/game-orchestrator` (`form` pops exactly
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
  looking around is free); damage, block break, block place, block/item interaction (`InteractEvent`,
  which covers opening chests) and entity interaction (`InteractEntityEvent`) are cancelled for them;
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
(decided, O3). A new match therefore always starts with a clean map, and its chests roll new loot when opened.

## New extension: `hunger-games`

No contract crate (nobody consumes it), no dependencies, no runtime work during matches. It registers its
loot tables at startup and provides the setup commands.

### Data: `extensions/hungergames/loot.toml` (written by commands, may be edited by hand)

Read once at startup and turned into loot table registrations (B2), so edits apply after a restart (O9).
Table keys are `hungergames:<name>`. Same shape as vanilla tables:

```toml
[[tables]]
name = "normal"                       # registered as hungergames:normal

[[tables.pools]]
rolls = [4, 8]                        # uniform, inclusive; a single number = constant
[[tables.pools.entries]]
weight = 10
item = { item = "minecraft:arrow" }
modifiers = [{ type = "set_count", count = [1, 3] }]
[[tables.pools.entries]]
weight = 2
item = { item = "minecraft:iron_sword" }
modifiers = [{ type = "enchant_randomly" }, { type = "set_damage", damage = [0.5, 1.0] }]

[[tables]]
name = "random"                       # one table per chest, picked when the chest is opened
[[tables.pools]]
rolls = 1
entries = [
  { loot_table = "hungergames:normal", weight = 60 },
  { loot_table = "hungergames:good",   weight = 25 },
  { loot_table = "hungergames:rare",   weight = 10 },
  { loot_table = "hungergames:food",   weight = 5 },
]

[[extend]]                            # appended to an existing table (vanilla or other extension)
table = "minecraft:chests/simple_dungeon"
[[extend.pools]]
rolls = 1
entries = [{ weight = 1, item = { item = "minecraft:golden_apple" } }]
```

`item` is a serialized `ItemSpec`. With 4-5 tables, assign a chooser table such as `hungergames:random` to
ordinary chests so every chest picks its table anew in every match, and a fixed table (for example
`hungergames:center`) to special chests. Validation happens in the host at registration (B2 point 5); the
extension only checks that the file parses and that table names are unique.

Config `config.toml`: `scan_blocks_per_tick` (default chosen at implementation, bounded so a scan never
stalls a tick). No other keys.

### Commands (each with its own permission node)

Chest commands work on the world the admin stands in.

| Command | Permission | Effect |
| --- | --- | --- |
| `/hg chests find <x1> <y1> <z1> <x2> <y2> <z2>` | `hungergames.setup` | Scans the box over several ticks (`Server::block` + `block_key`) for `chest`, `trapped_chest` and `barrel` (trapped chest support is unverified, spec 008 R8). Lists each with position and assigned table (`container_loot`), then a count: total, assigned, unassigned, non-empty. |
| `/hg chests set <table> <x> <y> <z>` | `hungergames.setup` | Assigns `table` (seed 0) to one chest. |
| `/hg chests set <table> here` | `hungergames.setup` | Arms a selection: the admin's next right-click on a chest (`InteractEvent::pos`, click cancelled) assigns it. Expires after 30 s. No look-at API exists, so the click picks the chest. |
| `/hg chests setall <table> <x1> <y1> <z1> <x2> <y2> <z2> [unassigned]` | `hungergames.setup` | Assigns `table` to every chest found in the box; with `unassigned` only to chests without a table. |
| `/hg chests clear <x> <y> <z> \| here` | `hungergames.setup` | Removes the table from one chest. |
| `/hg loot create <table>` | `hungergames.loot` | New table with one empty pool. |
| `/hg loot delete <table>` | `hungergames.loot` | Removes the table from `loot.toml`. |
| `/hg loot rolls <table> <pool> <min> <max>` | `hungergames.loot` | Rolls of a pool. |
| `/hg loot pool add <table>` / `pool remove <table> <pool>` | `hungergames.loot` | Pools of a table. |
| `/hg loot add <table> <pool> <weight> <min_count> <max_count>` | `hungergames.loot` | Adds the item in the admin's main hand (name, lore, enchantments kept) via `held_slot` + `slot`, with `set_count`. |
| `/hg loot addtable <table> <pool> <weight> <other_table>` | `hungergames.loot` | Adds a `loot_table` entry (chooser tables). |
| `/hg loot remove <table> <pool> <index>` | `hungergames.loot` | Index as shown by `list`. |
| `/hg loot list <table>` | `hungergames.loot` | Pools and entries with index, weight, count range, chance per pick. |

Loot commands edit `loot.toml` only and take effect after a restart (O9). Other item modifiers and
`[[extend]]` blocks are edited by hand. `set`/`setall` warn when the table has a `random_sequence` (every vanilla chest table has
one): with seed 0 it draws from the named sequence. Vanilla keeps one server-wide sequence that advances
across games, but each Steel clone gets fresh sequences from its seed (`RandomSequences::new(request.seed)`,
`steel-core/src/server/temporary/mod.rs:94`), so the same chest opened in the same order can give the same
items in every match. Wrapping a vanilla table in a `hungergames:` table (a `loot_table` entry) avoids this,
because the nested table uses the outer table's live random.
Lazy loot fills into the existing container, so `find` reports non-empty chests.

## Setup flow (admin, once per map)

1. Convert the map to Steel format and load it as a normal, saved world (not a RAM clone, which is never
   saved).
2. Write the loot tables (`/hg loot ...` or `loot.toml`), restart.
3. In the map: `/hg chests find <box>` to see all chests, `/hg chests setall hungergames:random <box>`, then
   `/hg chests set hungergames:center here` for special chests. `find` again until no chest is unassigned.
4. Save the world, copy it into `extensions/world-cloner/templates/<map>/`, add a `[[templates]]` entry.
5. `/orchestrator gametype create hungergames 24`, `/orchestrator gametype players hungergames 24 4` (G1),
   save an empty survival kit with `/orchestrator kit save`.
6. Per map: `/arena create hungergames <map>`, `/arena template hungergames <map> <map>` (A1),
   `/arena spawn set ...` for every pod, `/arena countdown hungergames 20` (A3),
   `/arena freshworld hungergames true` (A4).
7. Stats board: `/statsboard place hg hungergames`.

## Decisions

| # | Decision |
| --- | --- |
| O1 | Maps are converted to Steel format by the user's converter (B1 resolved). |
| O2 | Exact count or min..max per game type; when min is reached players get 20 s more (`fill_wait_seconds`, default 20) before the round starts (G1). |
| O3 | Only hunger games needs a new world per match: per game type flag `fresh_world` (A4). |
| O4 | Countdown is reported as `MatchState::Starting`; no ABI change (A3). |
| O5 | No chest refill during a match. Every match runs on a fresh clone (A4); chests roll new loot when opened. No deathmatch. A shrinking border was added later (README, `border_*` keys). |
| O6 | Stats board counts wins and losses only; stats-visualizer unchanged. |
| O7 | Dead players return to the lobby (arena-manager today). |
| O8 | A5 `MatchPrepared` (approved earlier) is dropped: loot is assigned at setup, so nothing needs to run when a match world is ready. |
| O9 | Hunger games uses Steel's loot tables with lazy, vanilla-style fill. Extensions can register new loot tables and extend any table (vanilla or extension) at startup; loot changes need a restart. |
| O10 | Loot `set_count` is capped at 64. |
| O11 | During the countdown players cannot interact with anything (blocks, items, containers, entities). |
| O12 | Chests can be picked by right-click (`here`). Hand edits to `loot.toml` need a server restart. |
| O13 | Extension loot tables support everything Steel already compiles for vanilla tables, through shared runtime helpers (no second implementation); extending = appending pools. Randomness per chest and match comes from seed 0 plus chooser tables. |
| O14 | Loot tables are assigned at setup and stored in the template; chests roll when opened, like vanilla. No runtime chest work, so unloaded chunks only matter at setup (refused). |

Nothing open.

## Order

1. Host spec 008 extension loot (B2, B3) – host stream.
2. arena-manager A1, A2, A4 (independent), then A3. game-orchestrator G1 in parallel (needs A2 for counts
   below the spawn count).
3. hunger-games: `loot.toml` editing and the `find` scan (need only existing API), then registration
   (needs B2) and `set`/`setall`/`clear` (needs B3).
4. Manual check: two maps, 4+ spawns each, 3 players queued: random map, countdown freezes, the same chest
   has different contents in two games of the same map, winner on the board.

## Implementation status

Built in `extension-example/hunger-games/` against the existing API only: crate skeleton, `config.toml`
(`scan_blocks_per_tick`, default 4096, at most 65536), `loot.toml` model with load, checks (parses, unique
table names, one target per entry) and save, every `/hg loot` command (reply says changes apply after a
restart), `/hg chests find <from> <to>` over several ticks (position and block per container, then the
count), and the `here` selection (`src/selection.rs`, 30 s, click cancelled) without a command using it.

`loot.toml` currently accepts entries `item` / `loot_table`, numbers constant / `[min, max]`, and the
modifiers `set_count`, `set_damage`, `enchant_randomly` (no options). Other spec 008 kinds (`empty`, quality,
bonus rolls, conditions, the other modifiers) fail to parse for now; with the spec 008 conversion the file
exposes every phase 1 kind (O13: as many as possible).

### Completed 2026-12-16

- **Registration at startup**: `hooks.on_content` reads `loot.toml` and calls `register_loot_table` /
  `add_loot_pools` (`src/loot/spec.rs`: `param_set = "minecraft:chest"`, `random_sequence: None`). Content
  callbacks run before init, so the host now exposes `ContentRegistry::data_directory()` (same
  `data_root/<name>` init receives; approved 2026-12-16).
- **`/hg chests set|setall|clear`** with `World::set_container_loot` (seed 0), `set|clear ... here` through
  the right-click selection. `setall` assigns each chunk in the tick it is read.
- **`find`** shows each container's table and the with/without counts (`World::container_loot`). The
  non-empty count is not shown: no binding reads a block container's items.

## Testing

Unit tests beside the code, as in arena-manager: allocator (template per arena, `>=` slots, used worlds
skipped), state machine (countdown ticks, quit during countdown is a loss and the match goes on).
Orchestrator G1: timer starts at min, max forms at once, drop below min cancels, late joiner does not reset,
exact mode unchanged. hunger-games: scan box iteration split across ticks, `loot.toml` → `LootTableSpec`
conversion. Host spec 008: the same table given as vanilla JSON (compiled) and as `LootTableSpec` (evaluated)
produces identical items for the same seed; pool algorithm against vanilla (rolls, bonus rolls, weight with quality and
luck), `loot_table` entries share the context random, appended pools run after the table's own, each
modifier against its vanilla counterpart, validation errors (unknown item, cycle), seed 0 on a table without
`random_sequence` rolls differently in two fresh worlds.
No tests restating constants.
