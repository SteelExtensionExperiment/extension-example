# Claude chat

Chat with Claude inside Steel. Claude answers in chat, can ask questions back, and can
act on the server through tools covering the runtime extension API.

## Setup

1. Set `ANTHROPIC_API_KEY` in the server's environment before starting it.
2. Build: `cargo build --release` and install `libclaude_mcp.so` like the other examples.
3. Claude is **off** at every start. `Junky1425` or the console runs `/claude-on`.

## Commands

| Command | Effect |
| --- | --- |
| `/claude` | Open a session; your chat then goes only to Claude |
| `/claude end` | Close the session |
| `/claude reset` | Clear the conversation |
| `/claude model opus\|sonnet` | Claude Opus 5.5 or Claude Sonnet 5.5 |
| `/claude effort medium\|high` | Effort level |
| `/claude status` | Show state and settings |
| `/claude-on`, `/claude-off` | Owner/console only; off ends every session |

Every player may use every tool (76, see `plan.md`). This includes kicking players,
clearing inventories, cloning worlds to disk and loading world templates from a path.
