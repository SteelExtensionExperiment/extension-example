# Implementation Plan: Arena Manager extension

**Branch**: `001-arena-manager` | **Date**: 2026-11-23 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/001-arena-manager/spec.md`

## Summary

Build the `arena-manager` extension and its `arena-manager-api` contract crate. The extension stores arenas and a lobby per game type, reserves an arena for each match request, obtains a world from `world-cloner:clone/v1` when none is free (within `max_worlds`), moves players in and applies the kit, tracks deaths and disconnects on the server tick, returns players to the lobby, reports results and removes idle worlds and their domains. The contract with the game registry and orchestrator is deferred (O2).

## Technical Context

**Language/Version**: Rust (the Steel checkout's `rust-toolchain.toml`; found by Cargo because this extension sits inside the checkout)

**Primary Dependencies**: `steel-extension-api` (path `../../steel-extension-api`, no `host` feature), `world-cloner-api` (path `../world-cloner-api`), `serde`, `toml`. Later `game-registry`'s API crate (O2). No new third-party crates.

**Storage**: `arenas.toml` (lobby and arenas, written on command) and `config.toml` in the extension data directory. Matches are memory only.

**Testing**: unit tests beside the code for the pure logic (arena allocation, the match state machine, persistence, command parsing, validation) behind a small host seam; the manual check in [quickstart.md](quickstart.md). Native test location is open (O1, research R10).

**Target Platform**: Linux server, vanilla Java clients.

**Project Type**: native extension (cdylib) plus a contract crate.

**Performance Goals**: none beyond the host's. Per tick it drains a death queue and advances a few matches.

**Constraints**:
- No async, no threads of its own. Death and quit handlers only enqueue; the tick resolves (research R8).
- Nothing waits for an `Operation`; all are polled on later ticks.
- No panics in production paths.

**Scale/Scope**: a handful of game types, tens of simultaneous matches at most.

## Constitution Check

| Principle | Status | How |
| --- | --- | --- |
| I. Stable Native Boundary | Pass, with an open item | The contract is stabby under a versioned key; its shape is deferred (O2), so nothing is published. |
| II. Modding-Grade Extensibility | Pass | Others use only the service; world-cloner keys and domain naming stay private. |
| III. Vanilla Parity First | Pass, open item | No gameplay logic here. Death and respawn handling relies on host behavior (R6). |
| IV. Foundation Rigor | Pass | No stubs. Tasks needing the registry or a host change wait; they are not faked. |
| V. Explicit Failure | Pass | Every rejection and failure carries a message; a corrupt data file refuses to start. |
| VI. Concurrency & Dependencies | Pass | No threads or async; one `SyncMutex` for the death queue; no new third-party crates. |
| VII. Verified Behavior | Pass, open point | Unit tests plus manual check; native test is O1. |

No violations.

## Project Structure

### Documentation (this feature)

```text
specs/001-arena-manager/
├── plan.md
├── spec.md
├── research.md
├── data-model.md
├── quickstart.md
├── tasks.md
├── contracts/
│   ├── service.md        # DRAFT, not published (O2)
│   └── commands.md
└── checklists/
    └── requirements.md
```

### Source Code

```text
arena-manager-api/
├── Cargo.toml
└── src/lib.rs               # NEW, draft until O2 is decided

arena-manager/
├── Cargo.toml
├── extension.toml
├── clippy.toml
└── src/
    ├── lib.rs               # NEW export_extension!, init, tick, event subscriptions
    ├── config.rs            # NEW config.toml parsing and validation
    ├── store.rs             # NEW arenas, lobby, arenas.toml load and save
    ├── commands.rs          # NEW /arena
    ├── allocator.rs         # NEW arena reservation, world cap, cleanup decisions (pure)
    ├── matches.rs           # NEW match state machine, deaths, draws, countdown (pure)
    ├── worlds.rs            # NEW world-cloner calls and Operation polling
    ├── transfer.rs          # NEW per-player move steps (R4)
    └── service.rs           # NEW match service (deferred, O2)
```

**Structure decision.** The decisions (allocation, match rules) are pure modules with no host types, so they are unit-testable. Host calls sit in `worlds.rs` and `transfer.rs` behind a small seam.

## Layout requirement

This extension sits in `extension-example/` of a Steel checkout, as `SteelExtensionMC/extension-example/arena-manager/` (crate and this spec) with its contract crate beside it as `extension-example/arena-manager-api/`. Crates reach the API through `../../steel-extension-api`. It depends on `world-cloner-api` by `../world-cloner-api`, and on the registry's API crate once it exists (`../<registry-api>`, O2).

## Platform dependencies

| This task | Waits for |
| --- | --- |
| T010, T011 | world-cloner T006 (clone service), which waits for host spec 005 T012 |
| T012 | world-cloner T008 (remove service), which waits for host spec 005 T018; and research R7 |
| T009, T013, T014 | O2 (registry and orchestrator contract) |
| T008 death handling for the respawn screen | R6: may need a host spec (next free number is 007) |

T001-T007 need none of these.

## Complexity Tracking

Empty.

## Decisions and status (2026-11-24, relayed by the coordinator session)

Implemented and unit tested: T001-T007, T015.

Decisions:

- **Dead players (R6):** the host refuses a world change while the player is dead (`steel-core/src/server/world_changes.rs:380`, "cannot change worlds while dead"). A death marks the player Lost at once. The move to the lobby happens in the `RespawnEvent` handler with `select_world` (lobby world key) then `teleport_to`. If `RespawnEvent` does not fire in a state where the player can be moved, record a host gap (next free spec number 008) and stop; do not work around it.
- **Tick rate:** `const TICKS_PER_SECOND: u32 = 20`, private to the extension, as in spleef. The host exposes none. `matches::Match::new` takes it as an argument.
- **Draw:** neither win nor loss for statistics; stats ignores it. A death and a quit in the same drained batch resolve as Draw for the death and Lost for the quit.
- **T008 is on hold** until world-cloner T010 lands, so death handling can be tested end to end against a real match.
- `MatchFinished` is emitted when the winner countdown ends, together with the arena release.
- The allocator reuses only Ready worlds; worlds being created count toward `max_worlds`.

Implemented since (2026-11-24): T008-T014 against the merged host specs 005 and 007 and `world-cloner-api`
(`host.rs` seam with a test fake, `worlds.rs`, `transfer.rs`, `runtime.rs`, `service.rs`). The service
`arena-manager:match/v1` is registered in `init`; `MatchFinished` / `MatchFailed` are emitted from the
server tick after every lock is released. `/arena remove` refuses an arena with a match, `/arena template`
checks the name against the `templates()` listing, and `/arena matches` exists.

Verified by unit tests against a fake host (73 tests): allocation, match rules, world lifecycle, player
step machines, the whole tick flow (start, place, death, respawn, countdown, result, cleanup, clone failure).

**Not verified on a live server** (no native test exists, O1; every item below needs a running host with
world-cloner and a template):

- `RespawnEvent` firing in a state where `select_world` is accepted (R6). If not, record a host gap
  (next spec number 008); do not work around it.
- That `QuitEvent` does not fire for a domain switch, which would cancel every match at placement.
- `teleport_to` right after `player_ready` when the destination chunk is not yet loaded (R4).
- That `destroy_temporary_domain` after `remove_world` is the right order and enough (R7).
- That `restore_inventory` in a temporary domain leaves the lobby inventory untouched (R5).
- The quickstart manual check.

Server tick rate is a private constant (20) in `runtime.rs`.

## Hunger-games changes A1-A4 (2026-12-14)

From `../../../hunger-games/specs/001-hunger-games/plan.md` ("Changes to existing extensions"). A5 is
dropped (O8). `arena-manager-api` is unchanged (O4).

- **A1** `Arena.template` (optional) wins over `GameTypeEntry.template` (`GameTypeEntry::template_of`).
  The allocator matches reusable worlds and clones on the effective template; `Allocation::NewWorld`
  carries it. Fitting arenas without any template are skipped; if none has one the request is
  rejected with `game type <x> has no template; run /arena template`, so one unconfigured arena never
  makes requests fail at random. `/arena template <gametype> <template> [arena]`.
- **A2** Arenas with `slot_count() >= players` fit (`allocate`, `can_host`). Candidates are shuffled
  with `std::hash::RandomState`; a free arena in a reusable Ready world is still preferred over a new
  world (as before), otherwise the first shuffled candidate gets a new world. `pick_spawns` takes a
  random subset of the slots in slot order, so exact-size arenas place players as before.
- **A3** `start_countdown_seconds` per game type, `/arena countdown` (`arena.countdown`), read when the
  match is requested. `State::Countdown { remaining_ticks }` between `Starting` and `Running`;
  `Effect::StartCountdown` titles every remaining player at the start of each second. Deaths and quits
  resolve as in `Running`. The runtime publishes the frozen players after each tick
  (`ArenaManager::set_frozen`), and the move, damage (victim or attacker), block break, block place,
  `InteractEvent` and `InteractEntityEvent` handlers only read that set, so no handler locks the
  runtime. A move is cancelled only when the block changes.
- **A4** `fresh_world` per game type, `/arena freshworld` (`arena.template`). Such a game type never
  gets `Allocation::Existing`. Its world is created with `WorldView.reusable = false`, so it is never
  allocated again and is removed by the normal idle cleanup. Deviation from the hunger-games plan
  wording ("marked used on release"): the mark is set at creation, which also keeps matches of other
  game types sharing the template out of the world while it runs; the outcome (only removed, never
  reallocated) is the same.

Tests: allocator (`>=` slots, arena template, random arena and slot subset, fresh world, non-reusable
world), state machine (countdown titles and start, quit and death during the countdown), runtime
(frozen set, titles, quit during the countdown does not cancel). Not verified on a live server: that
the freeze handlers cancel the client movement cleanly (the host reverts a cancelled move), and the
window of at most one tick between placement and the published frozen set.

### Platform gaps

None found. Every event used exists in `steel-extension-api` (`on_move_with`, `on_damage_with`,
`on_block_break_with`, `on_block_place_with`, `on_interact_with`, `on_interact_entity_with`, all
cancellable).
