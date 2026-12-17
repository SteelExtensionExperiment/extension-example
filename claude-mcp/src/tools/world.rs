//! Blocks, fills, time and weather in loaded worlds.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::fill::{FillMode, FillRequest, PatternEntry};
use steel_extension_api::worlds::Weather;
use steel_extension_api::{
    ApiResultExt, BlockPos, PlayerId, Position, Server, block_state_string, parse_block_state,
};

use super::{Outcome, Spec, spec, world_key};

#[derive(Deserialize, JsonSchema)]
struct NoInput {}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
pub struct Pos {
    x: i32,
    y: i32,
    z: i32,
}

impl From<Pos> for BlockPos {
    fn from(pos: Pos) -> Self {
        Self {
            x: pos.x,
            y: pos.y,
            z: pos.z,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct GetBlockInput {
    /// World key such as `domain:world`; omit for your chat partner's world.
    world: Option<String>,
    pos: Pos,
}

#[derive(Deserialize, JsonSchema)]
struct SetBlockInput {
    /// World key such as `domain:world`; omit for your chat partner's world.
    world: Option<String>,
    pos: Pos,
    /// Block state such as `minecraft:oak_stairs[facing=east]` or `stone`.
    block: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Shape {
    /// Box between `from` and `to`.
    Cuboid,
    /// Ball around `from` with `radius`.
    Sphere,
    /// Hollow ball around `from` with `radius` and `thickness`.
    Shell,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Mode {
    /// Every block in the region.
    All,
    /// Only air blocks.
    OnlyAir,
    /// Only non-air blocks.
    NonAir,
}

#[derive(Deserialize, JsonSchema)]
struct Weighted {
    /// Block state such as `stone`.
    block: String,
    /// Relative weight in the mix.
    weight: u32,
}

#[derive(Deserialize, JsonSchema)]
struct FillInput {
    /// World key such as `domain:world`; omit for your chat partner's world.
    world: Option<String>,
    shape: Shape,
    /// Cuboid corner, or sphere/shell center.
    from: Pos,
    /// Other cuboid corner; ignored for spheres.
    to: Option<Pos>,
    /// Sphere/shell radius in blocks.
    radius: Option<f64>,
    /// Shell thickness in blocks.
    thickness: Option<f64>,
    /// Block mix; one entry for a single block. Use `air` to clear.
    blocks: Vec<Weighted>,
    mode: Option<Mode>,
}

#[derive(Deserialize, JsonSchema)]
struct TimeInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    /// Total day time in ticks (0 = sunrise, 6000 = noon, 13000 = night).
    ticks: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum WeatherKind {
    Clear,
    Rain,
    Thunder,
}

#[derive(Deserialize, JsonSchema)]
struct WeatherInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    weather: WeatherKind,
    /// Duration in ticks (20 ticks = 1 second).
    duration_ticks: i32,
}

#[derive(Deserialize, JsonSchema)]
struct WorldRef {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct BorderInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    /// Side length in blocks.
    size: f64,
    /// Ticks to move there; 0 at once.
    #[serde(default)]
    ticks: i64,
}

#[derive(Deserialize, JsonSchema)]
struct LightningInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    x: f64,
    y: f64,
    z: f64,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "list_worlds",
            "List loaded world keys (`domain:world`).",
            list_worlds,
        ),
        spec(
            "get_block",
            "Read the block state at a position.",
            get_block,
        ),
        spec(
            "set_block",
            "Place one block with normal block updates.",
            set_block,
        ),
        spec(
            "fill",
            "Fill a cuboid, sphere or shell with a block mix, fast and without physics. \
             Every touched chunk must be loaded.",
            fill,
        ),
        spec(
            "world_info",
            "Height range, game and day time, weather, border size and whether it can be removed.",
            world_info,
        ),
        spec(
            "set_world_border",
            "Resize a world's border, at once or over time.",
            set_world_border,
        ),
        spec("set_time", "Set a world's day time.", set_time),
        spec("set_weather", "Set a world's weather.", set_weather),
        spec(
            "lightning",
            "Strike a harmless lightning effect at a position.",
            lightning,
        ),
    ]
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every tool shares the `spec` runner signature"
)]
fn list_worlds(server: &Server<'_>, _: PlayerId, _: NoInput) -> Result<Outcome, String> {
    let keys: Vec<String> = server
        .world_keys()
        .iter()
        .map(ToString::to_string)
        .collect();
    Ok(Outcome::Done(keys.join("\n")))
}

fn get_block(
    server: &Server<'_>,
    caller: PlayerId,
    input: GetBlockInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let state = server
        .block(key.as_str().into(), input.pos.into())
        .into_result()?;
    Ok(Outcome::Done(block_state_string(state).to_string()))
}

fn set_block(
    server: &Server<'_>,
    caller: PlayerId,
    input: SetBlockInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let state = parse_block_state(input.block.as_str().into()).into_result()?;
    server.with_world(&key, |world| {
        world.set_block(input.pos.into(), state).into_result()
    })??;
    Ok(Outcome::Done(format!("placed {}", input.block)))
}

fn fill(server: &Server<'_>, caller: PlayerId, input: FillInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let pattern = input
        .blocks
        .iter()
        .map(|entry| {
            Ok(PatternEntry {
                state: parse_block_state(entry.block.as_str().into()).into_result()?,
                weight: entry.weight,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let center = input.from.into();
    let radius = || {
        input
            .radius
            .ok_or("radius is required for spheres and shells")
    };
    let request = match input.shape {
        Shape::Cuboid => FillRequest::cuboid(
            center,
            input.to.ok_or("to is required for cuboids")?.into(),
            &pattern,
        ),
        Shape::Sphere => FillRequest::sphere(center, radius()?, &pattern),
        Shape::Shell => FillRequest::shell(
            center,
            radius()?,
            input.thickness.ok_or("thickness is required for shells")?,
            &pattern,
        ),
    };
    let mode = match input.mode.unwrap_or(Mode::All) {
        Mode::All => FillMode::All,
        Mode::OnlyAir => FillMode::OnlyAir,
        Mode::NonAir => FillMode::NonAir,
    };
    let report =
        server.with_world(&key, |world| world.fill(request.mode(mode)).into_result())??;
    Ok(Outcome::Done(format!(
        "{} blocks changed, {} unchanged",
        report.changed, report.unchanged
    )))
}

fn set_time(server: &Server<'_>, caller: PlayerId, input: TimeInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    server.with_world(&key, |world| world.set_day_time(input.ticks).into_result())??;
    Ok(Outcome::Done(format!("time set to {}", input.ticks)))
}

fn set_weather(
    server: &Server<'_>,
    caller: PlayerId,
    input: WeatherInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let weather = match input.weather {
        WeatherKind::Clear => Weather::Clear,
        WeatherKind::Rain => Weather::Rain,
        WeatherKind::Thunder => Weather::Thunder,
    };
    server.with_world(&key, |world| {
        world
            .set_weather(weather, input.duration_ticks)
            .into_result()
    })??;
    Ok(Outcome::Done("weather set".to_owned()))
}

fn lightning(
    server: &Server<'_>,
    caller: PlayerId,
    input: LightningInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    server.with_world(&key, |world| world.strike_lightning_effect(position))?;
    Ok(Outcome::Done("lightning struck".to_owned()))
}

fn world_info(server: &Server<'_>, caller: PlayerId, input: WorldRef) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let removable = server.world_is_removable(key.as_str().into());
    let summary = server.with_world(&key, |world| {
        format!(
            "{key}: y {}..={}, game time {}, day time {}, weather {:?}, border {:.0}, removable {removable}, server tick {}",
            world.min_y(),
            world.max_y(),
            world.game_time(),
            world.day_time(),
            world.weather(),
            world.world_border_size(),
            server.current_tick(),
        )
    })?;
    Ok(Outcome::Done(summary))
}

fn set_world_border(
    server: &Server<'_>,
    caller: PlayerId,
    input: BorderInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    server.with_world(&key, |world| {
        world
            .set_world_border_size(input.size, input.ticks)
            .into_result()
    })??;
    Ok(Outcome::Done(format!("border moving to {}", input.size)))
}
