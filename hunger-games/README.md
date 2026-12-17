# hunger-games

Steel extension: hunger-games loot tables in `loot.toml` and map setup commands. Matches run on the
existing chain (world-cloner, arena-manager, game-orchestrator); during a match this extension only
runs the PvP grace period and the shrinking border. Plan: [`specs/001-hunger-games/plan.md`](specs/001-hunger-games/plan.md).

## Status

Implemented: `config.toml`, `loot.toml` editing through `/hg loot`, registering its tables at startup, and
`/hg chests find|setall|set|clear|status|cancel`, including `here` (right-click a chest).

## Layout

Lives in `extension-example/` of a Steel checkout, so it reaches the API through
`../../steel-extension-api`. No dependencies on other extensions.

## Configuration

`extensions/hungergames/config.toml`; every key is optional and an invalid value stops the extension from
starting.

| Key | Default | Meaning |
| --- | --- | --- |
| `scan_blocks_per_tick` | 4096 | Blocks `/hg chests find` reads per scan and tick. From 1 to 65536. |
| `pvp_grace_seconds` | 30 | Seconds after a match starts (after arena-manager's start countdown) in which players cannot damage each other. 0 disables it. |
| `game_type` | `hungergames` | arena-manager game type whose matches get the PvP grace period and the shrinking border. |
| `border_first_shrink_seconds` | 420 | Seconds from the match start to the first border move. |
| `border_shrink_interval_seconds` | 300 | Seconds from one border move start to the next. |
| `border_shrink_blocks` | 10 | Blocks the border side length loses per move (like `/worldborder add -10`). 0 keeps the border. |
| `border_shrink_seconds` | 60 | Seconds one border move takes. |
| `border_warning_seconds` | 20 | Seconds before each move that the match's players are warned. |

The border starts from the size saved in the map template: set it with `/worldborder center` and
`/worldborder set` before saving the template. It never shrinks below 1 block.

## `loot.toml`

Stored in the extension data directory, written by `/hg loot` (temporary file, then rename) and may be
edited by hand. Commands load the file, change it and save it at once, so hand edits are kept. The tables
are registered at startup as `hungergames:<name>` (chest context, no `random_sequence`, so a chest rolls
different items in every match); `[[extend]]` pools are appended to the named table. A corrupt file or a
table the server refuses (unknown item, unknown referenced table, ...) stops the server from starting.
Changes apply after a server restart.

```toml
[[tables]]
name = "normal"                       # hungergames:normal

[[tables.pools]]
rolls = [4, 8]                        # uniform, inclusive; a single number = constant
[[tables.pools.entries]]
weight = 10
item = { item = "minecraft:arrow" }
modifiers = [{ type = "set_count", count = [1, 3] }]
[[tables.pools.entries]]
weight = 2
item = { item = "minecraft:iron_sword", name = "Blade" }
modifiers = [{ type = "enchant_randomly" }, { type = "set_damage", damage = [0.5, 1.0] }]

[[tables]]
name = "random"                       # chooser: one table per chest
[[tables.pools]]
rolls = 1
entries = [
  { loot_table = "hungergames:normal", weight = 60 },
  { loot_table = "hungergames:rare", weight = 10 },
]

[[extend]]                            # pools appended to an existing table
table = "minecraft:chests/simple_dungeon"
[[extend.pools]]
rolls = 1
entries = [{ weight = 1, item = { item = "minecraft:golden_apple" } }]
```

`item` holds an item description: `item`, and optionally `name`, `lore`, `enchantments`
(`[{ key, level }]`), `data` (`[{ key, value }]`), `glint` (`default`, `on`, `off`) and `unbreakable`.
Counts come from `set_count`. Every entry sets at most one of `item` and `loot_table`; one with neither drops nothing (vanilla's
`minecraft:empty` entry); `weight` defaults
to 1. Supported modifiers: `set_count` and `set_damage` (`add` optional), `enchant_randomly` and
`enchant_with_levels` (`levels`). Both enchant modifiers take optional `options`: enchantment keys, or one
`#tag`; left out, vanilla's default set is used. The extension
checks that the file parses and that table names are unique; keys, items and references are checked by
the server when the tables are registered.

## Commands

| Command | Permission |
| --- | --- |
| `/hg loot create <table>` | `hungergames.loot` |
| `/hg loot delete <table>` | `hungergames.loot` |
| `/hg loot rolls <table> <pool> <min> <max>` | `hungergames.loot` |
| `/hg loot pool add <table>` / `pool remove <table> <pool>` | `hungergames.loot` |
| `/hg loot add <table> <pool> <weight> <min_count> <max_count>` (player only) | `hungergames.loot` |
| `/hg loot addtable <table> <pool> <weight> <other_table>` | `hungergames.loot` |
| `/hg loot remove <table> <pool> <index>` | `hungergames.loot` |
| `/hg loot list <table>` | `hungergames.loot` |
| `/hg chests find <from> <to>` (player only) | `hungergames.setup` |
| `/hg chests setall <table> <from> <to> [unassigned]` (player only) | `hungergames.setup` |
| `/hg chests set <table> <pos>` / `set <table> here` (`here`: player only) | `hungergames.setup` |
| `/hg chests clear <pos>` / `clear here` (`here`: player only) | `hungergames.setup` |
| `/hg chests status` (player only) | `hungergames.setup` |
| `/hg chests cancel` (player only) | `hungergames.setup` |

`<table>` is a name in `loot.toml` (`normal` for `hungergames:normal`). Pools and entries are numbered
from 1, as `list` shows them. `add` stores the item in the main hand (name, lore, enchantments kept) with a
`set_count` of `min_count..max_count` (at most 64). `<other_table>` is a bare name for one of this file's
tables or a quoted full key, such as `"minecraft:chests/simple_dungeon"`.

`find` scans the box in the sender's world chunk by chunk over several ticks and then lists every chest,
trapped chest and barrel with its position, followed by the count. Click a line to teleport on top of
that container (`/tp`, so it needs the teleport permission and uses your current world). Y is clamped
to the world's height, so a narrow Y range (for example the arena's floor to its highest building)
makes the scan much faster.
Extensions cannot load chunks, so a chunk that is not loaded waits and is read once it loads. To cover a
whole map, fly over the parts that are not loaded yet. Every 5 seconds the sender gets the number of
chunks read and still waiting. `status` shows the same numbers, `cancel` stops the scan. A new `find`
replaces the sender's running one.

`setall` scans like `find` and gives every chest, trapped chest and barrel in the box `<table>`, each
chunk right after it is read; with `unassigned` only those without a table. It reports how many were
set, kept and refused (click a refused line to teleport there). `set` and `clear` change one container in
the sender's world; with `here` the next right-click on a container within 30 seconds picks it (the click
does not open it). In the chest commands `<table>` is a bare name (`random` for `hungergames:random`) or a
quoted full key. The table is stored with seed 0, so the chest rolls when a player first opens it.

Setup notes:
- Each half of a double chest is its own container; `setall` handles both, `here` only the clicked half.
- Opening a chest with a table fills it and removes the table, as in vanilla. Do not open assigned chests
  in the map before it is saved as a template; `find` shows which still have their table.
- Vanilla chest tables have a `random_sequence`, so a chest can roll the same items in every match. The
  commands warn when a table outside `hungergames:` is used; wrap it in a `hungergames:` table with a
  `loot_table` entry instead.
