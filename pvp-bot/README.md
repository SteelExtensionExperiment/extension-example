# PvP Bot Extension

Realistic Classic 1.8 & Modern PvP training/testing bot for SteelMC, modeled after `PvPBotPlugin1.8`.

## Features
- Native server-controlled player physics & `CombatProfile` (Classic 1.8 by default)
- Two-way ping simulation (inbound target position/hitbox history + outbound delayed swing/attack queue)
- Realistic W-tapping (brief sprint release after landing a hit to re-arm sprint knockback) & combat strafing
- Combo modes (`no_hit`, `reduced_reach`, `normal`) with configurable threshold, combo reach, and reset timer
- Immortal training mode & `deal_damage` toggle (0-damage knockback hits when `false`)

## Build
Run from the parent `SteelExtensionMC` directory:
```sh
cargo build --manifest-path extension-example/pvp-bot/Cargo.toml --release
```

## Commands (`/pvpbot`, permission `pvpbot.admin`)
- `/pvpbot spawn [name]` — spawns a PvP bot at your location
- `/pvpbot remove` / `/pvpbot despawn` — removes all active bots
- `/pvpbot info` — shows current bot settings and live combo state
- `/pvpbot reach <0.0..=10.0>`
- `/pvpbot cps <0.0..=40.0>`
- `/pvpbot ping <0..=1000> [jitter_ms]`
- `/pvpbot combomode <no_hit|reduced_reach|normal>`
- `/pvpbot comboreach <0.0..=10.0>`
- `/pvpbot immortal <bool>`
- `/pvpbot dealdamage <bool>`
- `/pvpbot wtap <bool>`
- `/pvpbot strafe <bool>`
- `/pvpbot style <classic|modern>`
