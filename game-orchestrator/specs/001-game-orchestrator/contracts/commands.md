# Contract: commands

Two trees registered with `CommandBuilder` (pattern: `extension-example/worldedit/src/lib.rs:359-386`). Each subcommand has its own permission node and is denied without it. Player nodes default to allowed; administrator nodes default to denied.

## `/queue` (players)

| Syntax | Permission (default) | Effect |
| --- | --- | --- |
| `/queue join <gametype>` | `orchestrator.queue` (allow) | Joins the queue (spec D2-D3, FR-005). Moves the player if already queued elsewhere. Player only. |
| `/queue leave` | `orchestrator.queue` (allow) | Leaves the queue. |
| `/queue` | `orchestrator.queue` (allow) | Own queue, position, `n/max` players (`(min m)` when the game type has a minimum), the fill wait left, chosen kit; if not queued, enabled game types with the same counts. |

## `/orchestrator` (administrators)

| Syntax | Permission (deny) | Effect |
| --- | --- | --- |
| `/orchestrator gametype create <name> <players>` | `orchestrator.gametype` | Creates a game type, enabled, no kits. `<players>` at least 2. |
| `/orchestrator gametype players <name> <max> [<min>]` | `orchestrator.gametype` | Sets the maximum and the minimum (`2 <= min <= max`); without `<min>` the count is exact. The queue is re-evaluated at once. Warns when arena-manager reports no arena of the game type for `max` players (`Matches::can_host`). |
| `/orchestrator gametype wait <name> <seconds>` | `orchestrator.gametype` | Sets the fill wait (at least 1 s, default 20), used only when min < max. Takes effect at once, also for a running wait. |
| `/orchestrator gametype enable\|disable <name>` | `orchestrator.gametype` | Switches a game type. Disable clears its queue with a message. |
| `/orchestrator gametype remove <name>` | `orchestrator.gametype` | Removes the game type, its kits, signs and choices; clears its queue. |
| `/orchestrator gametype list` | `orchestrator.list` | Game types: player count (`max` or `min-max` with the wait), enabled, kits, queue size. |
| `/orchestrator kit save <gametype> <kit>` | `orchestrator.kit` | Stores the sender's slots 0-40 and game mode as the kit, replacing an earlier one. Player only. |
| `/orchestrator kit load <gametype> <kit>` | `orchestrator.kit` | Replaces the sender's inventory and game mode with the kit (O4). Player only. |
| `/orchestrator kit remove <gametype> <kit>` | `orchestrator.kit` | Removes the kit; choices for it become invalid. |
| `/orchestrator kit list <gametype>` | `orchestrator.list` | Kits of the game type. |
| `/orchestrator open [<hours>]` | `orchestrator.session` | Opens queueing; with hours, closes it after that time (at most `max_session_hours`). Without hours it stays open (O7). |
| `/orchestrator close` | `orchestrator.session` | Closes queueing, clears every queue with a message. Running matches finish. |
| `/orchestrator status` | `orchestrator.list` | Open or closed, time left, game types, running matches. |
| `/orchestrator queues` | `orchestrator.list` | Each queue with player names in order. |
| `/orchestrator match <gametype> <player>...` | `orchestrator.match` | Requests a match on behalf of min..max named players (O8). |
| `/orchestrator sign list` | `orchestrator.sign` | Registered signs with ids and positions (O9). |
| `/orchestrator sign remove <id>` | `orchestrator.sign` | Unregisters a sign (O9). |

## Signs (not commands)

An administrator edits a sign and writes, on the first lines:

```text
[Queue]            [Kit]
skywars            skywars
                   knight
```

Line 1 is the header, line 2 the game type, line 3 (kit signs) the kit. The sign-edit event validates the game type and kit; on success it registers the sign, rewrites the lines to a readable form (game type in a color for queue signs, kit name for kit signs) and replies; on failure it cancels the edit with a message. Permission to register: `orchestrator.sign`. Right-click: `orchestrator.queue`. The exact rewritten text is not contract.

## Rules

- `<gametype>` and `<kit>` completion come from the stored game types and kits.
- `<player>` accepts online players only.
- Every change to game types, kits, signs or state is saved at once and the reply says so (same as arena-manager O8: saving small files on the tick thread is accepted unless the user decides otherwise).
- Matches cannot be requested from the console except through `match` (`<player>` names online players).
- **Fill wait** (game types with min < max), evaluated on every server tick: the queue reaching `min` starts the wait and tells the queued players (`<gametype> starts in <s> s, <n>/<max> players`); the last 5 seconds are counted down as a title (the seconds, subtitle `<gametype> starts`); the queue reaching `max` requests a match at once; the end of the wait requests a match with the oldest `min(queue, max)` players; the queue falling below `min` cancels the wait and tells the players. A player joining during the wait does not restart it. A capacity rejection holds and retries the request as before, without a new wait.

## Errors

| Condition | Message |
| --- | --- |
| Queueing closed | `queueing is closed` |
| Game type unknown | `unknown game type <name>` |
| Game type disabled | `game type <name> is disabled` |
| No kit chosen | `choose a kit for <gametype> at a kit sign first` |
| In a match | `you are in a match` |
| Already queued, same game type | `you are already queued for <gametype>` |
| Game type exists | `game type <name> already exists` |
| Kit unknown | `unknown kit <gametype>/<kit>` |
| Wrong player count | `<gametype> needs exactly <n> players`, or `<gametype> needs <min> to <max> players` |
| Non-player runs `kit save/load` or `queue join` | `this command needs a player` |
| Player not online | `player <name> is not online` |
| Missing permission | The host's standard denial. |
