# steel-soup

Instant mushroom stew healing and feeding extension for Steel.

Right-clicking `minecraft:mushroom_stew` (in air or on a block) immediately:
- restores `heal_amount` health (default `7.0` = 3.5 hearts, clamped to the player's `max_health`), or
- if already at max health and hungry (`food_level < 20`), restores `food_amount` food (default `7` = 3.5 shanks, clamped to `20`) with `saturation` (default `7.2`),
- replaces the consumed stew with `minecraft:bowl` in the hand that triggered the interaction, and cancels the vanilla interaction.

## Build & package

From the parent Steel repository root:

```sh
cargo build --manifest-path extension-example/steel-soup/Cargo.toml --release
```

Or package as a ZIP archive into `extensions/steel-soup.zip`:

```sh
python3 package-extension.py extension-example/steel-soup
```

## Configuration

Optional settings in `extensions/steel-soup/config.toml` (or `[extensions.config]` in `config/config.toml`):

```toml
heal_amount = 7.0
food_amount = 7
saturation = 7.2
allow_offhand = true
```
