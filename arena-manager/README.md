# arena-manager

Steel extension: arenas per game type, a match state machine, a world limit and cleanup.
Contract crate: [`arena-manager-api`](../arena-manager-api/src/lib.rs). Spec:
[`specs/001-arena-manager/`](specs/001-arena-manager/spec.md).

## Status

Implemented: `config.toml` and `arenas.toml`, the `/arena` commands (including `matches`), the arena and
world allocator, the match state machine, world cloning and removal through `world-cloner`, player
transfers and temporary domain retirement through `minigame`, the `arena-manager:match/v1` service
and the `MatchFinished` / `MatchFailed` actions. The match runtime has unit tests against a fake
host. The open points are listed in `specs/001-arena-manager/plan.md`.

## Layout

Lives in `extension-example/` of a Steel checkout, so it reaches the API through
`../../steel-extension-api`. Other extensions' contracts are referenced by sibling path. Ownership
rules: `specs/extensions-workflow.md` in the Steel checkout.

Install the [Minigame](../minigame/README.md) and [World Cloner](../world-cloner/README.md)
extensions alongside Arena Manager. Steel loads both dependencies before Arena Manager.

## Configuration

`extensions/arena-manager/config.toml`; every key is optional and an invalid value stops the extension from starting.

| Key | Default | Meaning |
| --- | --- | --- |
| `max_worlds` | 4 | Most arena worlds existing or being created at once. At least 1. |
| `winner_return_delay_seconds` | 10 | Countdown before the last player standing returns to the lobby. |
| `player_ready_timeout_seconds` | 15 | How long to wait for a player after a domain switch. |

Arenas and the lobby are stored in `arenas.toml` in the extension data directory. It is written by
the commands (write to a temporary file, then rename). A corrupt file stops the extension from
starting, with the file and cause in the message.

Per game type, `arenas.toml` also holds (all optional, set by commands):

| Key | Default | Meaning |
| --- | --- | --- |
| `template` | none | World-cloner template its arenas clone, unless an arena has its own `template`. |
| `start_countdown_seconds` | 0 | Frozen countdown after every player is placed; 0 starts at once. |
| `fresh_world` | false | Every match gets a newly cloned world, removed after the match and never reused. |

## Commands

Each subcommand has its own permission node; without it the command is denied.

| Command | Permission |
| --- | --- |
| `/arena create <gametype> <arena>` | `arena.create` |
| `/arena remove <gametype> <arena>` | `arena.remove` |
| `/arena spawn set <gametype> <arena> <slot>` (player only) | `arena.spawn` |
| `/arena spawn remove <gametype> <arena> <slot>` | `arena.spawn` |
| `/arena spawn list <gametype> <arena>` | `arena.list` |
| `/arena template <gametype> <template> [arena]` | `arena.template` |
| `/arena countdown <gametype> <seconds>` | `arena.countdown` |
| `/arena freshworld <gametype> <true\|false>` | `arena.template` |
| `/arena list` | `arena.list` |
| `/arena matches` | `arena.matches` |
| `/arena lobby set <survival\|creative\|adventure\|spectator>` (player only) | `arena.lobby` |

Spawns are stored as coordinates only, without a world key: stand in a copy of the map when you set
them. An arena is complete with contiguous slots 1..N, N at least 2. `/arena remove` refuses an arena with a
running match and `/arena matches` lists matches (`arena.matches`). `/arena template` checks the name
against the `world-cloner` templates; with an arena it sets that arena's map, which wins over the game
type's template. `/arena create` creates the game type when it is new. `countdown` and `freshworld`
apply from the next match.

A match is placed in a random complete arena with at least as many spawns as players; players get a
random subset of its spawns, in slot order. During a start countdown the match is reported as
`Starting`, players see a title each second and cannot leave their block, take or deal damage, break
or place blocks or interact with blocks, items or entities. A death or quit during the countdown is a
loss and the match goes on; with one player or none left it ends as a running match would.

## Caller rules (service `arena-manager:match/v1`)

- Calls run on the server tick thread and never block.
- Emit `MatchFinished` / `MatchFailed` only after releasing every lock.
- Arena-manager polls its `world-cloner` `Operation`s on later ticks; callers never see them.
- A capacity rejection is retried by the caller; arena-manager has no queue.
- Requires a lobby (`/arena lobby set`), a template per arena or game type and a Ready template.
