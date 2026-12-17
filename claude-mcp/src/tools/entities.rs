//! Living entities near a position: inspect, hurt, affect, ignite, remove; holograms; bots.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::effects::Effect;
use steel_extension_api::entities::EntityId;
use steel_extension_api::players::Uuid;
use steel_extension_api::{ApiResultExt, Billboard, HologramId, PlayerId, Position, Server};

use super::{Outcome, Spec, spec, world_key};

#[derive(Deserialize, JsonSchema)]
struct NearInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    x: f64,
    y: f64,
    z: f64,
    /// Half side of the search cube in blocks.
    radius: f64,
}

#[derive(Deserialize, JsonSchema)]
struct EntityRef {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    /// Entity id from `entities_near`.
    id: i32,
    /// Entity UUID from `entities_near`.
    uuid: String,
}

#[derive(Deserialize, JsonSchema)]
struct HurtInput {
    #[serde(flatten)]
    entity: EntityRef,
    /// Damage type key such as `minecraft:generic` or `minecraft:magic`.
    cause: String,
    amount: f32,
}

#[derive(Deserialize, JsonSchema)]
struct AffectInput {
    #[serde(flatten)]
    entity: EntityRef,
    /// Effect key such as `minecraft:glowing`.
    effect: String,
    duration_ticks: i32,
    #[serde(default)]
    amplifier: i32,
}

#[derive(Deserialize, JsonSchema)]
struct IgniteInput {
    #[serde(flatten)]
    entity: EntityRef,
    ticks: i32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Facing {
    /// Never turns.
    Fixed,
    /// Turns around the vertical axis.
    Vertical,
    /// Turns around the horizontal axis.
    Horizontal,
    /// Always faces the viewer.
    Center,
}

#[derive(Deserialize, JsonSchema)]
struct HologramInput {
    /// World key; omit for your chat partner's world.
    world: Option<String>,
    x: f64,
    y: f64,
    z: f64,
    /// Plain text; `\n` for more lines.
    text: String,
    facing: Option<Facing>,
}

#[derive(Deserialize, JsonSchema)]
struct HologramText {
    /// Hologram number from `create_hologram`.
    hologram: u64,
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct HologramRef {
    /// Hologram number from `create_hologram`.
    hologram: u64,
}

#[derive(Deserialize, JsonSchema)]
struct BotInput {
    /// Key of a prepared temporary world (`domain:world`).
    world: String,
    name: String,
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Deserialize, JsonSchema)]
struct BotRef {
    /// Bot name.
    name: String,
}

/// Holograms created by Claude, numbered for later edits.
static HOLOGRAMS: Mutex<(u64, Vec<(u64, HologramId)>)> = Mutex::new((0, Vec::new()));
/// Bots spawned by Claude by name; only these may be despawned.
static BOTS: Mutex<Option<HashMap<String, PlayerId>>> = Mutex::new(None);

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "entities_near",
            "List living entities (mobs and players) within a cube: id, uuid, type, position.",
            near,
        ),
        spec(
            "entity_health",
            "Read an entity's health and maximum health.",
            health,
        ),
        spec(
            "hurt_entity",
            "Damage an entity like normal combat (armor, events, death apply).",
            hurt,
        ),
        spec(
            "affect_entity",
            "Give a living entity a potion effect.",
            affect,
        ),
        spec(
            "ignite_entity",
            "Set an entity on fire for some ticks.",
            ignite,
        ),
        spec("remove_entity", "Remove a non-player entity.", remove),
        spec(
            "create_hologram",
            "Create floating text; returns its number.",
            create_hologram,
        ),
        spec(
            "set_hologram_text",
            "Change a hologram's text.",
            set_hologram_text,
        ),
        spec("remove_hologram", "Remove a hologram.", remove_hologram),
        spec(
            "spawn_bot",
            "Spawn a visible server-controlled player in a prepared temporary world.",
            spawn_bot,
        ),
        spec(
            "despawn_bot",
            "Remove a bot spawned with spawn_bot.",
            despawn_bot,
        ),
    ]
}

fn entity_id(entity: &EntityRef) -> Result<EntityId, String> {
    let uuid = Uuid::parse(&entity.uuid).ok_or_else(|| format!("invalid uuid {}", entity.uuid))?;
    Ok(EntityId {
        id: entity.id,
        uuid,
    })
}

fn near(server: &Server<'_>, caller: PlayerId, input: NearInput) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    let found = server.with_world(&key, |world| {
        world.entities_near(position, input.radius).into_result()
    })??;
    let lines: Vec<String> = found
        .iter()
        .map(|info| {
            format!(
                "id {} uuid {} {} at {:.1} {:.1} {:.1}",
                info.id, info.uuid, info.kind, info.position.x, info.position.y, info.position.z
            )
        })
        .collect();
    Ok(Outcome::Done(if lines.is_empty() {
        "no living entities there".to_owned()
    } else {
        lines.join("\n")
    }))
}

fn health(server: &Server<'_>, caller: PlayerId, input: EntityRef) -> Result<Outcome, String> {
    let id = entity_id(&input)?;
    let key = world_key(server, caller, input.world)?;
    let vitals = server.with_world(&key, |world| world.entity_vitals(id).into_result())??;
    Ok(Outcome::Done(format!(
        "health {:.1}/{:.1}",
        vitals.health, vitals.maximum
    )))
}

fn hurt(server: &Server<'_>, caller: PlayerId, input: HurtInput) -> Result<Outcome, String> {
    let id = entity_id(&input.entity)?;
    let key = world_key(server, caller, input.entity.world)?;
    let hurt = server.with_world(&key, |world| {
        world
            .hurt_entity(id, input.cause.as_str().into(), input.amount, None.into())
            .into_result()
    })??;
    Ok(Outcome::Done(
        if hurt {
            "hurt"
        } else {
            "not hurt (immune or invulnerable)"
        }
        .to_owned(),
    ))
}

fn affect(server: &Server<'_>, caller: PlayerId, input: AffectInput) -> Result<Outcome, String> {
    let id = entity_id(&input.entity)?;
    let key = world_key(server, caller, input.entity.world)?;
    let effect = Effect::new(&input.effect, input.duration_ticks, input.amplifier);
    let changed =
        server.with_world(&key, |world| world.affect_entity(id, effect).into_result())??;
    Ok(Outcome::Done(
        if changed {
            "effect applied"
        } else {
            "effect not applied"
        }
        .to_owned(),
    ))
}

fn ignite(server: &Server<'_>, caller: PlayerId, input: IgniteInput) -> Result<Outcome, String> {
    let id = entity_id(&input.entity)?;
    let key = world_key(server, caller, input.entity.world)?;
    server.with_world(&key, |world| {
        world.ignite_entity(id, input.ticks).into_result()
    })??;
    Ok(Outcome::Done("ignited".to_owned()))
}

fn remove(server: &Server<'_>, caller: PlayerId, input: EntityRef) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let removed =
        server.with_world(&key, |world| world.remove_entity(input.id).into_result())??;
    Ok(Outcome::Done(
        if removed { "removed" } else { "no such entity" }.to_owned(),
    ))
}

fn create_hologram(
    server: &Server<'_>,
    caller: PlayerId,
    input: HologramInput,
) -> Result<Outcome, String> {
    let key = world_key(server, caller, input.world)?;
    let billboard = match input.facing.unwrap_or(Facing::Center) {
        Facing::Fixed => Billboard::Fixed,
        Facing::Vertical => Billboard::Vertical,
        Facing::Horizontal => Billboard::Horizontal,
        Facing::Center => Billboard::Center,
    };
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    let id = server
        .create_hologram(
            key.as_str().into(),
            position,
            input.text.as_str().into(),
            billboard,
        )
        .into_result()?;
    let mut holograms = HOLOGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
    holograms.0 += 1;
    let number = holograms.0;
    holograms.1.push((number, id));
    Ok(Outcome::Done(format!("hologram {number} created")))
}

fn hologram(number: u64) -> Result<HologramId, String> {
    HOLOGRAMS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .1
        .iter()
        .find(|(n, _)| *n == number)
        .map(|(_, id)| *id)
        .ok_or_else(|| format!("no hologram {number}"))
}

fn set_hologram_text(
    server: &Server<'_>,
    _: PlayerId,
    input: HologramText,
) -> Result<Outcome, String> {
    let id = hologram(input.hologram)?;
    server
        .set_hologram_text(id, input.text.as_str().into())
        .into_result()?;
    Ok(Outcome::Done("text changed".to_owned()))
}

fn remove_hologram(
    server: &Server<'_>,
    _: PlayerId,
    input: HologramRef,
) -> Result<Outcome, String> {
    let id = hologram(input.hologram)?;
    server.remove_hologram(id).into_result()?;
    HOLOGRAMS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .1
        .retain(|(n, _)| *n != input.hologram);
    Ok(Outcome::Done("hologram removed".to_owned()))
}

fn spawn_bot(server: &Server<'_>, _: PlayerId, input: BotInput) -> Result<Outcome, String> {
    let position = Position {
        x: input.x,
        y: input.y,
        z: input.z,
    };
    let bot = server
        .spawn_bot(
            input.world.as_str().into(),
            input.name.as_str().into(),
            position,
        )
        .into_result()?;
    BOTS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(input.name.clone(), bot);
    Ok(Outcome::Done(format!("bot {} spawned", input.name)))
}

fn despawn_bot(server: &Server<'_>, _: PlayerId, input: BotRef) -> Result<Outcome, String> {
    let bot = BOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .remove(&input.name)
        .ok_or_else(|| format!("no bot named {}", input.name))?;
    server.despawn_bot(bot).into_result()?;
    Ok(Outcome::Done(format!("bot {} removed", input.name)))
}
