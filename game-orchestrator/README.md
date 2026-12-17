# game-orchestrator

Steel extension: the central control of a PvP tournament. Players queue per game type by command or sign, choose a kit per game type, and when a queue is full (or has reached its minimum and the fill wait ran out) the orchestrator asks arena-manager for a match. Results are forwarded as `MatchResult` for stats-visualizer.

Spec, plan and contracts: [`specs/001-game-orchestrator/`](specs/001-game-orchestrator/spec.md). The contract crate is the sibling `../game-orchestrator-api`; this extension depends on `arena-manager` and `../arena-manager-api`.

## Layout

The crate sits two levels below a Steel checkout so `../../steel-extension-api` resolves. Rules are host-free modules (`queues`, `access`, `kits`, `signs`, `config`, `store`, `orchestrator`) with unit tests; `commands`, `arena`, `service`, `host` and `lib.rs` are the host glue.

## Configuration

`config.toml` (optional, in the extension's directory):

| Key | Default | Meaning |
| --- | --- | --- |
| `retry_interval_ticks` | 40 | Ticks between retries while arenas are full or a player is completing a transfer. |
| `max_session_hours` | 24 | Upper bound for `/orchestrator open <hours>`. |
| `managed_game_types` | `[]` | Game types whose extension supplies equipment, rules and results. These queues accept players without a selected kit. |

Per game type in `gametypes.toml`: `players` is the maximum, optional `min_players` (absent: exact count) and `fill_wait_seconds` (default 20, used only when the minimum is below the maximum). A queue that reaches the minimum waits that long for more players, counting the last 5 seconds down as a title; reaching the maximum starts at once, falling below the minimum cancels the wait.

Game types, kits, signs, kit choices and the open/closed state are saved by commands in `gametypes.toml`, `signs.toml`, `choices.toml` and `state.toml`. A corrupt file stops the extension from starting and the message names it. Queueing is closed after the first start.

## Commands

Players (`orchestrator.queue`, allowed by default): `/queue`, `/queue join <gametype>`, `/queue leave`.

Administrators, each subcommand with its own node: `/orchestrator gametype create|players <name> <max> [min]|wait <name> <seconds>|enable|disable|remove|list` (`orchestrator.gametype`, `list` is `orchestrator.list`), `kit save|load|remove` (`orchestrator.kit`), `kit list`, `status`, `queues` (`orchestrator.list`), `open [hours]`, `close` (`orchestrator.session`), `match <gametype> <player>...` (`orchestrator.match`), `sign list|remove <id>` (`orchestrator.sign`).

`kit save` stores the administrator's whole inventory and game mode as the host's `InventorySnapshot`; `kit load` replaces them. To edit a kit: load it, change it (also with `/invsee`), save it again.

## Signs

Write `[Queue]` and the game type, or `[Kit]`, the game type and the kit, on the first lines of a sign. It is registered by world and position (permission `orchestrator.sign`) and rewritten to plain text. Right-clicking acts as `/queue join` or as choosing the kit. Editing a registered sign to other text unregisters it.

## Rules for callers

- Match formation, fill waits, retries and results run on the tick thread and never block.
- Consumers read results through the action `game-orchestrator:match_result/v1`, emitted once per finished match after the orchestrator released its lock. The service `game-orchestrator:games/v1` lists game types.
- The orchestrator holds a group while all arenas are occupied or one of its players is still transferring, and retries every `retry_interval_ticks`. Other rejections return the group to the front of the queue and notify its players.
