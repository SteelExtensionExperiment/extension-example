# claude-mcp — Plan

Status: v1 implemented (compiles, clippy clean, not yet tested on a live server).

## Goal

Chat with Claude from inside Steel. A player opens a session with `/claude`;
from then on their normal chat messages go to Claude (hidden from others),
Claude answers in chat, can ask questions back, and can act on the server
through tools backed by `steel-extension-api`.

```text
/claude                         → open session (player's model + effort)
player chat "build a tower"     → ChatEvent cancelled, text queued for Claude
  → worker thread: anthropic crate, Messages API tool-use loop
      → tool call → scheduler::run_later → runs on tick thread
      ← tool result (channel)
  → Claude reply → run_later → sent only to that player
player chat "make it taller"    → same conversation continues
/claude end                     → close session, drop history
```

Note: despite the name, v1 is **not** an MCP server. It is a Claude API client
with game tools. (Rename to `claude-agent`? Decide before first code.)

## Decided

- **Fully inside Steel.** One extension; no external CLI, no MCP server, no
  sidecar process. Only outbound HTTPS to the Claude API.
- **Session chat (1b).** `/claude` opens a session; while open, the player's
  plain chat goes to Claude, is cancelled for everyone else, and Claude's reply
  is sent only to that player. `/claude end` closes it.
- **Conversation.** Per-player multi-turn history; Claude may ask questions,
  player answers in chat. Tool calls may happen inside any turn.
- **Per-player model/effort (2b).**
  - `/claude model opus|sonnet` → `claude-opus-5-5` | `claude-sonnet-5-5` (only these two).
  - `/claude effort medium|high` (only these two).
  - Effort always sent explicitly (`output_config.effort`): API defaults differ
    (Opus 5.5 = medium, Sonnet 5.5 = high). Both models support both levels.
  - Changing top-level effort mid-conversation can invalidate prompt cache;
    acceptable for v1.

## Implemented defaults (chosen without explicit answer; change if wanted)

- Every player may use `/claude` and **every tool** (user decision: "able for everyone").
- New player default: Sonnet 5.5, effort medium. Choice kept in memory until restart.
- One reply in flight per player; extra chat while Claude answers is rejected.
- Max 25 tool rounds per message, `max_tokens` 16 000 (no streaming needed).
- API key only from `ANTHROPIC_API_KEY`; without it `/claude-on` refuses.
- On an API error the conversation rolls back to before that message.
- Replies: one chat line per text line, `[Claude]` prefix in aqua; errors red.
- World/domain operations are awaited up to 1200 ticks.

## Command surface

| Command | Effect |
| --- | --- |
| `/claude` | Open session (no-op + hint if already open) |
| `/claude end` | Close session, drop history |
| `/claude reset` | Keep session, clear history |
| `/claude model opus\|sonnet` | Set player's model |
| `/claude effort medium\|high` | Set player's effort |
| `/claude status` | Show model, effort, session state |
| `/claude-on` | **Owner only.** Enable Claude: `/claude` usable by players |
| `/claude-off` | **Owner only.** Disable Claude: `/claude` refused, chat no longer routed to Claude |

### Global switch (`/claude-on`, `/claude-off`)

- Only player `Junky1425` and the server console may run them; everyone else
  gets "no permission".
- Off → every `/claude …` subcommand (except `status`?) is refused, and chat
  from players with a session is no longer intercepted.
- Owner identity: match by **player name** `Junky1425` (user decision).
  Known risk: in offline mode anyone joining as `Junky1425` passes the check;
  a name change locks the owner out. Accepted.

Decided:
- **Off at every server start.** State is memory only, never persisted.
- **`/claude-off` ends all open sessions**: history dropped, in-flight requests
  cancelled (drop the future), each affected player told "Claude was disabled".
- **Server console may run `/claude-on` / `/claude-off`** in addition to the owner.

## Building blocks (verified in `steel-extension-api`)

| Need | API |
| --- | --- |
| `/claude` command | `src/command/` (builder) |
| Intercept chat | `ChatEvent`: `player()`, `message()`, `set_cancelled(true)` |
| Run tool on tick from worker | `scheduler::run_later` (any thread; needs `Hooks::enable_scheduler` in pre-init) |
| Drop session on leave | quit event (`subscribe_quit` / `on_quit`) |
| Stop worker on unload | `register_shutdown` (runs in reverse init order) |

## Tools (76, every player may use all)

Covers every runtime-callable `Server`/`World` method of `steel-extension-api`:
players, inventory (incl. custom items, snapshots), blocks/fill/replace/temporary
blocks, biomes, container loot, drops, projectiles, entities (find, hurt, effect,
ignite, remove), holograms, bots, particles, sounds, HUD (sidebar, tab list, boss
bars, read-only menus), permissions (read), combat presets, world info/border/time/
weather, domains, world templates and clones (RAM or **disk**).

Not exposed, and why:
- Startup-only registration (content, block/item/entity/fluid behaviors, generators,
  events, commands, loot tables, hooks, services): cannot run mid-game.
- `player_data`/`entity_data` stores, `set_item_data`: other extensions' private data.
- Entity storage (`store_entity`, `restore_entity`, ...): pet-capture system bound to
  player domain paths.
- `control_entity`, `control_bot`: need per-tick AI/input callbacks.
- `send_plugin_message`: raw bytes for client mods.
- Duplicates: `teleport` (= `teleport_to`), `message` (= `send_message`),
  `set_block_with_flags`, `pop_resource` (= `drop_item`).
- `hud_conflicts`, `is_chunk_loaded`, `is_connected`: diagnostics only.

## Flow per message

1. Chat handler: if player has an open session → cancel event, push text to the
   worker queue. If a request is already in flight → reply "Claude is still
   thinking" and drop or queue (see open question). Never blocks the tick.
2. Worker: append user message, call Messages API with system prompt, tools,
   player's model + effort.
3. While `stop_reason == ToolUse`: each tool call → `run_later` job runs against
   `&Server`, sends result back over a channel; worker waits (worker thread only).
4. Final `reply.text()` → `run_later` job sends it to the player.

## Open questions

1. **Runtime.** One Tokio runtime on a background thread, started at init,
   dropped in `register_shutdown` callback (cancels in-flight requests). OK?
2. **Tool surface v1.** Candidates:
   - read-only: list players, player position/inventory, get block, list worlds
   - write: set block / fill region, give item, teleport, send message
   - `run_command` as the player (powerful, simplest)
   Which for v1?
3. **Permissions.** Who may use `/claude`? Tools run with the player's
   permissions or the console's?
4. **Limits / cost.** Max tool iterations per message, `max_tokens`, one
   in-flight request per player (queue or reject extra messages)?
5. **Defaults.** Default model + effort for a new player? Persist the choice
   across restarts, or memory only?
6. **Config.** API key from `ANTHROPIC_API_KEY` env or extension config file?
   System prompt fixed or configurable?
7. **Output.** Long replies: chunk into several chat lines? Stream partial text
   or send once finished? Visual marker (e.g. `[Claude]` prefix, color)?
8. **Console.** Sessions for players only, or also the server console?

## Research: `anthropic` Rust SDK

Source: https://platform.claude.com/docs/en/cli-sdks-libraries/sdks/rust

- Crate `anthropic`, **beta**: minor releases before 1.0 may break. API version `2026-10-21`.
- Async on Tokio (`macros`, `rt-multi-thread`). Rust ≥ 1.94.1 (we use nightly-2026-11-17, OK).
- `Client::from_env()` reads `ANTHROPIC_API_KEY`; `ClientBuilder` for key/timeout/retries in code.
- Tool use: tool input as Rust type + `schemars` → `ToolInputSchema`; loop while
  `stop_reason == ToolUse`, answer with `call.result(..)` / `call.error_result(..)`.
- Conversation: `params.add_message(reply).add_message(MessageParam::user(..))`.
- Effort: `.output_config(OutputConfig::new().effort(EffortLevel::Medium|High))`.
- Streaming: `create_stream().accumulate()`; required for large `max_tokens`. Dropping cancels.
- Retries: 2 by default (conn errors, 408/409/429/5xx). Timeout default 10 min.
- Features of interest: `schemars`, `test-util` (`MockHttpClient` for tests), `native-tls`.
- API key: never log it.

## Layout (follows other examples)

```text
extension-example/claude-mcp/
├── Cargo.toml        # cdylib + rlib, own [workspace], path dep on steel-extension-api
├── extension.toml
├── README.md
└── src/
    ├── lib.rs        # entry, hooks, command + chat registration
    ├── session.rs    # per-player session, history, model/effort
    ├── agent.rs      # worker thread, runtime, tool-use loop
    └── tools/        # one module per tool group
```

## Milestones

_Fill after open questions are answered._
