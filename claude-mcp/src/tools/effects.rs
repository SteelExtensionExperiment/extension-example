//! Particles, sounds, potion effect removal, movement speed and flight.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::effects::{Particle, SoundCategory};
use steel_extension_api::{ApiResultExt, PlayerId, Position, Server};

use super::{Outcome, Spec, spec, target, world_key};

#[derive(Deserialize, JsonSchema)]
struct ParticleInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    /// Particle key such as `minecraft:flame`, `minecraft:dust` or `minecraft:block`.
    particle: String,
    x: f64,
    y: f64,
    z: f64,
    count: i32,
    /// Random offset per axis in blocks.
    #[serde(default)]
    spread: f64,
    #[serde(default)]
    speed: f64,
    /// RGB color for `minecraft:dust`, e.g. 16711680 for red.
    color: Option<u32>,
    /// Dust scale.
    scale: Option<f32>,
    /// Block state for block particles.
    block: Option<String>,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Category {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Players,
    Ambient,
    Voice,
    Ui,
}

impl From<Category> for SoundCategory {
    fn from(category: Category) -> Self {
        match category {
            Category::Master => Self::Master,
            Category::Music => Self::Music,
            Category::Records => Self::Records,
            Category::Weather => Self::Weather,
            Category::Blocks => Self::Blocks,
            Category::Hostile => Self::Hostile,
            Category::Neutral => Self::Neutral,
            Category::Players => Self::Players,
            Category::Ambient => Self::Ambient,
            Category::Voice => Self::Voice,
            Category::Ui => Self::Ui,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct SoundInput {
    /// Sound key such as `minecraft:entity.experience_orb.pickup`.
    sound: String,
    category: Category,
    /// 1.0 is normal.
    volume: f32,
    /// 0.5 to 2.0; 1.0 is normal.
    pitch: f32,
    /// Play only for this player (at their position); omit to play at `x y z` in `world`.
    player: Option<String>,
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
struct RemoveEffectInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Effect key such as `minecraft:poison`.
    effect: String,
}

#[derive(Deserialize, JsonSchema)]
struct SpeedInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Walking speed; vanilla default 0.1.
    walk: Option<f32>,
    /// Flying speed; vanilla default 0.05.
    fly: Option<f32>,
}

#[derive(Deserialize, JsonSchema)]
struct FlightInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    allow: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ActionBarInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    text: String,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "spawn_particle",
            "Show a particle burst to nearby players.",
            particle,
        ),
        spec(
            "play_sound",
            "Play a sound at a position, or only for one player.",
            sound,
        ),
        spec(
            "remove_effect",
            "Remove a potion effect from a player.",
            remove_effect,
        ),
        spec(
            "set_speed",
            "Set a player's walking and/or flying speed.",
            set_speed,
        ),
        spec(
            "set_allow_flight",
            "Allow or forbid flying outside creative and spectator.",
            set_allow_flight,
        ),
        spec(
            "send_action_bar",
            "Show text above a player's hotbar.",
            action_bar,
        ),
    ]
}

fn particle(
    server: &Server<'_>,
    caller: PlayerId,
    input: ParticleInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    let mut particle = Particle::new(&input.particle, position, input.count)
        .spread(input.spread, input.spread, input.spread)
        .speed(input.speed);
    if let Some(color) = input.color {
        particle = particle.dust(color, input.scale.unwrap_or(1.0));
    }
    if let Some(block) = &input.block {
        particle = particle.block(block);
    }
    let seen = server.with_world(&key, |world| world.spawn_particle(particle).into_result())??;
    Ok(Outcome::Done(format!("{seen} players saw it")))
}

fn sound(server: &Server<'_>, caller: PlayerId, input: SoundInput) -> Result<Outcome, String> {
    let category = input.category.into();
    if let Some(name) = input.player.as_deref() {
        let player = target(server, caller, Some(name))?;
        server
            .play_sound_to(
                player,
                input.sound.as_str().into(),
                category,
                input.volume,
                input.pitch,
            )
            .into_result()?;
        return Ok(Outcome::Done(format!("played for {name}")));
    }
    let (Some(x), Some(y), Some(z)) = (input.x, input.y, input.z) else {
        return Err("give x, y and z, or a player".to_owned());
    };
    let key = world_key(server, caller, input.world)?;
    server.with_world(&key, |world| {
        world
            .play_sound(
                input.sound.as_str().into(),
                Position { x, y, z },
                category,
                input.volume,
                input.pitch,
            )
            .into_result()
    })??;
    Ok(Outcome::Done("sound played".to_owned()))
}

fn remove_effect(
    server: &Server<'_>,
    caller: PlayerId,
    input: RemoveEffectInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let active = server
        .remove_effect(player, input.effect.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(
        if active {
            "effect removed"
        } else {
            "effect was not active"
        }
        .to_owned(),
    ))
}

fn set_speed(server: &Server<'_>, caller: PlayerId, input: SpeedInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    if let Some(walk) = input.walk {
        server.set_walk_speed(player, walk).into_result()?;
    }
    if let Some(fly) = input.fly {
        server.set_fly_speed(player, fly).into_result()?;
    }
    Ok(Outcome::Done("speed set".to_owned()))
}

fn set_allow_flight(
    server: &Server<'_>,
    caller: PlayerId,
    input: FlightInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.set_allow_flight(player, input.allow).into_result()?;
    Ok(Outcome::Done(format!("flight allowed: {}", input.allow)))
}

fn action_bar(
    server: &Server<'_>,
    caller: PlayerId,
    input: ActionBarInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .send_action_bar(player, input.text.as_str().into())
        .into_result()?;
    Ok(Outcome::Done("shown".to_owned()))
}
