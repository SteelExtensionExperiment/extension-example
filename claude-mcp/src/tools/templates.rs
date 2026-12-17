//! Saved-world templates, clones (RAM or disk) and worlds with their own clock.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::{
    ApiResultExt, BlockPos, CloneSettings, CloneStorage, CloneTarget, PlayerId, Server,
    TemplateState, TemplateStatus, WorldSettings,
};

use super::domains::{Level, Mode};
use super::{Outcome, Spec, spec};

#[derive(Deserialize, JsonSchema)]
struct LoadInput {
    /// Template name to load under.
    template: String,
    /// Directory of a saved world holding `region/` and `level.toml`.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct TemplateRef {
    template: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Target {
    /// Start a new temporary domain.
    NewDomain,
    /// Join the domain named in the key.
    ExistingDomain,
}

impl From<Target> for CloneTarget {
    fn from(target: Target) -> Self {
        match target {
            Target::NewDomain => Self::NewTemporaryDomain,
            Target::ExistingDomain => Self::ExistingDomain,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Storage {
    /// Lost when removed or on restart.
    Ram,
    /// Saved to disk.
    Disk,
}

#[derive(Deserialize, JsonSchema)]
struct CloneInput {
    /// Loaded template name.
    template: String,
    /// New world key `domain:world`.
    world: String,
    target: Target,
    storage: Storage,
    seed: Option<i64>,
    /// Override spawn; omit to keep the template's.
    spawn_x: Option<i32>,
    spawn_y: Option<i32>,
    spawn_z: Option<i32>,
    game_mode: Option<Mode>,
    difficulty: Option<Level>,
}

#[derive(Deserialize, JsonSchema)]
struct CreateInput {
    /// New world key `domain:world`.
    world: String,
    /// Registered generator key, e.g. `minecraft:overworld` or `minecraft:flat`.
    generator: String,
    target: Target,
    #[serde(default)]
    seed: i64,
    spawn_x: i32,
    spawn_y: i32,
    spawn_z: i32,
    game_mode: Mode,
    difficulty: Level,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "load_world_template",
            "Load a saved world directory as a template for cloning. Waits until loaded.",
            load,
        ),
        spec("template_status", "Loading state of a template.", status),
        spec(
            "clone_world",
            "Copy a loaded template into a new world, in RAM or saved to disk. Waits until ready.",
            clone,
        ),
        spec(
            "create_world_own_clock",
            "Create a RAM-only world from a generator that keeps its own clock, in a new or \
             existing domain. Waits until ready.",
            create,
        ),
    ]
}

fn load(server: &Server<'_>, _: PlayerId, input: LoadInput) -> Result<Outcome, String> {
    let operation = server
        .load_world_template(input.template.as_str().into(), input.path.as_str().into())
        .into_result()?;
    Ok(Outcome::Pending(
        operation,
        format!("template {} loaded", input.template),
    ))
}

fn status(server: &Server<'_>, _: PlayerId, input: TemplateRef) -> Result<Outcome, String> {
    let status = Option::<TemplateStatus>::from(
        server.world_template_status(input.template.as_str().into()),
    )
    .ok_or_else(|| format!("template {} was never loaded", input.template))?;
    let state = match status.state {
        TemplateState::Loading => "loading",
        TemplateState::Ready => "ready",
        TemplateState::Failed => "failed",
    };
    Ok(Outcome::Done(format!(
        "{state}, {} chunks {}",
        status.chunks, status.message
    )))
}

fn clone(server: &Server<'_>, _: PlayerId, input: CloneInput) -> Result<Outcome, String> {
    let spawn = match (input.spawn_x, input.spawn_y, input.spawn_z) {
        (Some(x), Some(y), Some(z)) => Some(BlockPos { x, y, z }),
        (None, None, None) => None,
        _ => return Err("give all of spawn_x, spawn_y, spawn_z or none".to_owned()),
    };
    let settings = CloneSettings {
        seed: input.seed.into(),
        spawn: spawn.into(),
        default_game_mode: input.game_mode.map(Mode::game_mode).into(),
        difficulty: input.difficulty.map(Level::difficulty).into(),
    };
    let storage = match input.storage {
        Storage::Ram => CloneStorage::Ram,
        Storage::Disk => CloneStorage::Disk,
    };
    let operation = server
        .clone_world(
            input.template.as_str().into(),
            input.world.as_str().into(),
            input.target.into(),
            settings,
            storage,
        )
        .into_result()?;
    Ok(Outcome::Pending(
        operation,
        format!("world {} is ready", input.world),
    ))
}

fn create(server: &Server<'_>, _: PlayerId, input: CreateInput) -> Result<Outcome, String> {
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
        .create_world(
            input.world.as_str().into(),
            input.generator.as_str().into(),
            input.target.into(),
            settings,
        )
        .into_result()?;
    Ok(Outcome::Pending(
        operation,
        format!("world {} is ready", input.world),
    ))
}
