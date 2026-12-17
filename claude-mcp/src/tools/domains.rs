//! Temporary (RAM-only) domains and worlds.
//!
//! The extension API only creates RAM-only worlds: they are lost when the domain is
//! destroyed or the server stops.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::{
    ApiResultExt, BlockPos, Difficulty, GameMode, PlayerId, Server, WorldSettings,
};

use super::{Outcome, Spec, spec, target};

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

impl Mode {
    pub const fn game_mode(self) -> GameMode {
        match self {
            Self::Survival => GameMode::Survival,
            Self::Creative => GameMode::Creative,
            Self::Adventure => GameMode::Adventure,
            Self::Spectator => GameMode::Spectator,
        }
    }
}

impl Level {
    pub const fn difficulty(self) -> Difficulty {
        match self {
            Self::Peaceful => Difficulty::Peaceful,
            Self::Easy => Difficulty::Easy,
            Self::Normal => Difficulty::Normal,
            Self::Hard => Difficulty::Hard,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct CreateWorldInput {
    /// Domain name: lowercase letters, digits and `_`.
    domain: String,
    /// World name inside the domain, e.g. `main`. The world key becomes `domain:world`.
    world: String,
    /// Registered generator key, e.g. `minecraft:overworld` or `minecraft:flat`.
    generator: String,
    #[serde(default)]
    seed: i64,
    /// Spawn block position chosen for this world.
    spawn_x: i32,
    spawn_y: i32,
    spawn_z: i32,
    game_mode: Mode,
    difficulty: Level,
}

#[derive(Deserialize, JsonSchema)]
struct DomainInput {
    /// Domain name.
    domain: String,
}

#[derive(Deserialize, JsonSchema)]
struct WorldInput {
    /// World key `domain:world`.
    world: String,
}

#[derive(Deserialize, JsonSchema)]
struct JoinDomainInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Domain name.
    domain: String,
}

#[derive(Deserialize, JsonSchema)]
struct SelectWorldInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// World key `domain:world` in the player's current domain.
    world: String,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "create_domain",
            "Create a new isolated domain with its first world (RAM-only, lost when destroyed \
             or on restart). Waits until the world is ready.",
            create_domain,
        ),
        spec(
            "add_world",
            "Add another RAM-only world to an existing temporary domain. Waits until ready.",
            add_world,
        ),
        spec(
            "remove_world",
            "Remove a runtime world; its players move to the domain's default world.",
            remove_world,
        ),
        spec(
            "destroy_domain",
            "Retire a temporary domain: refuses new entries and removes it after everyone left.",
            destroy_domain,
        ),
        spec(
            "join_domain",
            "Move a player into another domain (inventory and state are saved and restored).",
            join_domain,
        ),
        spec(
            "select_world",
            "Move a player to another loaded world of their current domain.",
            select_world,
        ),
    ]
}

fn create(server: &Server<'_>, input: CreateWorldInput, primary: bool) -> Result<Outcome, String> {
    let key = format!("{}:{}", input.domain, input.world);
    let settings = WorldSettings {
        seed: input.seed,
        spawn: BlockPos {
            x: input.spawn_x,
            y: input.spawn_y,
            z: input.spawn_z,
        },
        default_game_mode: input.game_mode.game_mode(),
        difficulty: input.difficulty.difficulty(),
    };
    let operation = server
        .create_temporary_world(
            key.as_str().into(),
            input.generator.as_str().into(),
            settings,
            primary,
        )
        .into_result()?;
    Ok(Outcome::Pending(operation, format!("world {key} is ready")))
}

fn create_domain(
    server: &Server<'_>,
    _: PlayerId,
    input: CreateWorldInput,
) -> Result<Outcome, String> {
    create(server, input, true)
}

fn add_world(server: &Server<'_>, _: PlayerId, input: CreateWorldInput) -> Result<Outcome, String> {
    if !server.domain_is_temporary(input.domain.as_str().into()) {
        return Err(format!("{} is not a temporary domain", input.domain));
    }
    create(server, input, false)
}

fn remove_world(server: &Server<'_>, _: PlayerId, input: WorldInput) -> Result<Outcome, String> {
    let operation = server
        .remove_world(input.world.as_str().into())
        .into_result()?;
    Ok(Outcome::Pending(
        operation,
        format!("{} removed", input.world),
    ))
}

fn destroy_domain(server: &Server<'_>, _: PlayerId, input: DomainInput) -> Result<Outcome, String> {
    if !server.domain_is_temporary(input.domain.as_str().into()) {
        return Err(format!("{} is not a temporary domain", input.domain));
    }
    server
        .destroy_temporary_domain(input.domain.as_str().into())
        .into_result()?;
    // Retirement waits for every player to leave, so it is not awaited here.
    Ok(Outcome::Done(format!(
        "{} is retiring; it is removed once everyone has left",
        input.domain
    )))
}

fn join_domain(
    server: &Server<'_>,
    caller: PlayerId,
    input: JoinDomainInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .switch_domain(player, input.domain.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("moving to {}", input.domain)))
}

fn select_world(
    server: &Server<'_>,
    caller: PlayerId,
    input: SelectWorldInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .select_world(player, input.world.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("moving to {}", input.world)))
}
