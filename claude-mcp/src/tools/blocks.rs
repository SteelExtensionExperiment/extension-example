//! Block replacement, temporary blocks, biomes, container loot, item drops and projectiles.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::fill::ReplaceFilter;
use steel_extension_api::items::ItemSpec;
use steel_extension_api::loot::ContainerLoot;
use steel_extension_api::projectiles::{Impact, ProjectileSpec};
use steel_extension_api::{ApiResultExt, PlayerId, Position, Server, parse_block_state};

use super::world::Pos;
use super::{Outcome, Spec, spec, world_key};

#[derive(Deserialize, JsonSchema)]
struct ReplaceInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    from: Pos,
    to: Pos,
    /// Exact block states to replace, e.g. `["stone", "dirt"]`.
    #[serde(default)]
    replace: Vec<String>,
    /// Also replace air, plants and fluids.
    #[serde(default)]
    replaceable: bool,
    /// Block state to put in their place.
    block: String,
}

#[derive(Deserialize, JsonSchema)]
struct TemporaryInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    pos: Pos,
    /// Block state to place for a while.
    block: String,
    /// Ticks until the old block returns (20 ticks = 1 second).
    duration_ticks: u32,
}

#[derive(Deserialize, JsonSchema)]
struct PosInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    pos: Pos,
}

#[derive(Deserialize, JsonSchema)]
struct BiomeInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    from: Pos,
    to: Pos,
    /// Biome key such as `minecraft:desert`.
    biome: String,
}

#[derive(Deserialize, JsonSchema)]
struct LootInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    pos: Pos,
    /// Loot table key such as `minecraft:chests/simple_dungeon`; omit to clear.
    table: Option<String>,
    #[serde(default)]
    seed: i64,
}

#[derive(Deserialize, JsonSchema)]
struct DropInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    x: f64,
    y: f64,
    z: f64,
    /// Item key such as `minecraft:apple`.
    item: String,
    count: i32,
}

#[derive(Deserialize, JsonSchema)]
struct ThrowInput {
    /// Thrower; omit for the player you are chatting with.
    player: Option<String>,
    /// Item shown as the projectile, e.g. `minecraft:snowball`.
    item: String,
    /// Blocks per tick (1.5 is a snowball).
    speed: f32,
    /// Downward acceleration per tick (0.03 is a snowball, 0 flies straight).
    gravity: f64,
    /// Ticks before it disappears.
    lifetime_ticks: u32,
    /// Aim at this point instead of where the player looks.
    target_x: Option<f64>,
    target_y: Option<f64>,
    target_z: Option<f64>,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "replace_blocks",
            "In a box, replace the given block states (and/or replaceable blocks) with one block.",
            replace,
        ),
        spec(
            "set_temporary_block",
            "Place a block that turns back into the current block after a while.",
            temporary,
        ),
        spec("biome_at", "Read the biome at a position.", biome_at),
        spec(
            "set_biomes",
            "Paint a biome into a box (chunks must be loaded).",
            set_biomes,
        ),
        spec(
            "container_loot",
            "Read the pending loot table of a chest/barrel at a position.",
            container_loot,
        ),
        spec(
            "set_container_loot",
            "Set or clear the loot table a container generates when first opened.",
            set_container_loot,
        ),
        spec(
            "clear_container",
            "Empty a container and drop its pending loot.",
            clear_container,
        ),
        spec("drop_item", "Drop an item entity at a position.", drop_item),
        spec(
            "throw_item",
            "Throw an item projectile from a player (cosmetic; nothing happens on impact).",
            throw_item,
        ),
    ]
}

fn replace(server: &Server<'_>, caller: PlayerId, input: ReplaceInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let states = input
        .replace
        .iter()
        .map(|block| parse_block_state(block.as_str().into()).into_result())
        .collect::<Result<_, _>>()?;
    let filter = ReplaceFilter {
        states,
        replaceable: input.replaceable,
    };
    let state = parse_block_state(input.block.as_str().into()).into_result()?;
    let report = server.with_world(&key, |world| {
        world
            .replace_blocks(input.from.into(), input.to.into(), filter, state)
            .into_result()
    })??;
    Ok(Outcome::Done(format!("{} blocks replaced", report.changed)))
}

fn temporary(
    server: &Server<'_>,
    caller: PlayerId,
    input: TemporaryInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let placed = parse_block_state(input.block.as_str().into()).into_result()?;
    let claimed = server.with_world(&key, |world| {
        let expected = world.block(input.pos.into()).into_result()?;
        world
            .set_temporary_block(input.pos.into(), expected, placed, input.duration_ticks)
            .into_result()
    })??;
    Ok(Outcome::Done(if claimed {
        "placed temporarily".to_owned()
    } else {
        "refused (block changed or already temporary)".to_owned()
    }))
}

fn biome_at(server: &Server<'_>, caller: PlayerId, input: PosInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let biome = server.with_world(&key, |world| {
        Option::<steel_extension_api::stabby::string::String>::from(
            world.biome_at(input.pos.into()),
        )
        .map(|biome| biome.to_string())
    })?;
    biome
        .map(Outcome::Done)
        .ok_or_else(|| "chunk not loaded".to_owned())
}

fn set_biomes(server: &Server<'_>, caller: PlayerId, input: BiomeInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let changed = server.with_world(&key, |world| {
        world
            .set_biomes(
                input.from.into(),
                input.to.into(),
                input.biome.as_str().into(),
            )
            .into_result()
    })??;
    Ok(Outcome::Done(format!("{changed} biome cells changed")))
}

fn container_loot(
    server: &Server<'_>,
    caller: PlayerId,
    input: PosInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let loot = server.with_world(&key, |world| {
        world.container_loot(input.pos.into()).into_result()
    })??;
    Ok(Outcome::Done(match Option::<ContainerLoot>::from(loot) {
        Some(loot) => format!("{} (seed {})", loot.table, loot.seed),
        None => "no pending loot".to_owned(),
    }))
}

fn set_container_loot(
    server: &Server<'_>,
    caller: PlayerId,
    input: LootInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let loot = input.table.as_deref().map(|table| ContainerLoot {
        table: table.into(),
        seed: input.seed,
    });
    server.with_world(&key, |world| {
        world
            .set_container_loot(input.pos.into(), loot.into())
            .into_result()
    })??;
    Ok(Outcome::Done("loot set".to_owned()))
}

fn clear_container(
    server: &Server<'_>,
    caller: PlayerId,
    input: PosInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    server.with_world(&key, |world| {
        world.clear_container(input.pos.into()).into_result()
    })??;
    Ok(Outcome::Done("container emptied".to_owned()))
}

fn drop_item(server: &Server<'_>, caller: PlayerId, input: DropInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    let item = ItemSpec::new(&input.item).count(input.count);
    server.with_world(&key, |world| world.drop_item(position, item).into_result())??;
    Ok(Outcome::Done(format!(
        "dropped {} {}",
        input.count, input.item
    )))
}

extern "C" fn ignore_impact(_: Server<'_>, _: Impact<'_>, _: u64) {}

fn throw_item(server: &Server<'_>, caller: PlayerId, input: ThrowInput) -> Result<Outcome, String> {
    let player = super::target(server, caller, input.player.as_deref())?;
    let key = world_key(server, player, None)?;
    let spec = ProjectileSpec {
        speed: input.speed,
        uncertainty: 0.0,
        gravity: input.gravity,
        lifetime: input.lifetime_ticks,
    };
    let item = ItemSpec::new(&input.item);
    let aim = match (input.target_x, input.target_y, input.target_z) {
        (Some(x), Some(y), Some(z)) => Some(Position { x, y, z }),
        (None, None, None) => None,
        _ => return Err("give all of target_x, target_y, target_z or none".to_owned()),
    };
    server.with_world(&key, |world| {
        match aim {
            Some(aim) => world.throw_projectile_towards(player, aim, item, spec, ignore_impact, 0),
            None => world.throw_projectile(player, item, spec, ignore_impact, 0),
        }
        .into_result()
    })??;
    Ok(Outcome::Done("thrown".to_owned()))
}
