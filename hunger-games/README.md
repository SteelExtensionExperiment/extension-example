# hunger-games

Steel extension: hunger-games loot tables in `loot.toml` and map setup commands. Matches run on the
existing chain (world-cloner, arena-manager, game-orchestrator); this extension does no work during a
match. Plan: [`specs/001-hunger-games/plan.md`](specs/001-hunger-games/plan.md).

## Status

Implemented: `config.toml`, `loot.toml` editing through `/hg loot`, and `/hg chests find|status|cancel`.
Waiting on host spec 008 (extension loot tables): registering the tables at startup, assigning tables to
chests (`/hg chests set|setall|clear`, including `here`), and the assigned-table column of `find`. Until
then `loot.toml` is edited and checked, but not used by the server.

## Layout

Lives in `extension-example/` of a Steel checkout, so it reaches the API through
`../../steel-extension-api`. No dependencies on other extensions.

## Configuration

`extensions/hungergames/config.toml`; every key is optional and an invalid value stops the extension from
starting.

| Key | Default | Meaning |
| --- | --- | --- |
| `scan_blocks_per_tick` | 4096 | Blocks `/hg chests find` reads per scan and tick. From 1 to 65536. |

## `loot.toml`

Stored in the extension data directory, written by `/hg loot` (temporary file, then rename) and may be
edited by hand. Commands load the file, change it and save it at once, so hand edits are kept. A corrupt
file stops the extension from starting. Changes apply after a server restart.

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
Counts come from `set_count`. Every entry sets exactly one of `item` and `loot_table`; `weight` defaults
to 1. Supported modifiers: `set_count` and `set_damage` (`add` optional), `enchant_randomly`. The extension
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
