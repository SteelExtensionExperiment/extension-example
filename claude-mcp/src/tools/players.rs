//! Player lookup, movement, state and messages.

use schemars::JsonSchema;
use serde::Deserialize;
use steel_extension_api::effects::Effect;
use steel_extension_api::events::Location;
use steel_extension_api::players::CombatProfile;
use steel_extension_api::{ApiResultExt, PlayerId, Server};

use super::domains::Mode;
use super::{Outcome, Spec, location, spec, target};

#[derive(Deserialize, JsonSchema)]
struct NoInput {}

#[derive(Deserialize, JsonSchema)]
struct PlayerInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TeleportInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// World key such as `domain:world`; omit to stay in the player's world.
    world: Option<String>,
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Deserialize, JsonSchema)]
struct GameModeInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    mode: Mode,
}

#[derive(Deserialize, JsonSchema)]
struct HealthInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Health points (one heart = 2), clamped to the player's maximum.
    health: f32,
}

#[derive(Deserialize, JsonSchema)]
struct FoodInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Food level 0-20.
    food: i32,
    /// Saturation, clamped to the food level.
    saturation: f32,
}

#[derive(Deserialize, JsonSchema)]
struct ExperienceInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Experience points to add; negative removes.
    #[serde(default)]
    points: i32,
    /// Experience levels to add; negative removes.
    #[serde(default)]
    levels: i32,
}

#[derive(Deserialize, JsonSchema)]
struct EffectInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Effect key such as `minecraft:speed`.
    effect: String,
    /// Duration in ticks (20 ticks = 1 second).
    duration_ticks: i32,
    /// 0 is level I.
    #[serde(default)]
    amplifier: i32,
}

#[derive(Deserialize, JsonSchema)]
struct PermissionInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    /// Dotted permission node such as `essentials.home`.
    node: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum CombatPreset {
    /// Current Minecraft combat.
    Modern,
    /// 1.8-style combat (no cooldown, old knockback).
    Classic,
    /// The server's configured default.
    Default,
}

#[derive(Deserialize, JsonSchema)]
struct CombatInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    preset: CombatPreset,
}

#[derive(Deserialize, JsonSchema)]
struct KickInput {
    player: String,
    reason: String,
}

#[derive(Deserialize, JsonSchema)]
struct MessageInput {
    /// Player name; omit to send to everyone online.
    player: Option<String>,
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct TitleInput {
    /// Player name; omit for the player you are chatting with.
    player: Option<String>,
    title: String,
    #[serde(default)]
    subtitle: String,
    /// Fade-in, stay and fade-out in ticks.
    fade_in: i32,
    stay: i32,
    fade_out: i32,
}

pub fn specs() -> Vec<Spec> {
    vec![
        spec(
            "list_players",
            "List online players with world, position and health.",
            list,
        ),
        spec(
            "player_info",
            "Location, health, food, game mode and held item of a player.",
            info,
        ),
        spec(
            "teleport",
            "Teleport a player to coordinates, optionally in another loaded world of their domain.",
            teleport,
        ),
        spec(
            "set_game_mode",
            "Change a player's game mode.",
            set_game_mode,
        ),
        spec("set_health", "Set a player's health.", set_health),
        spec(
            "set_food",
            "Set a player's food level and saturation.",
            set_food,
        ),
        spec(
            "give_experience",
            "Add or remove experience points and levels.",
            give_experience,
        ),
        spec("add_effect", "Give a player a potion effect.", add_effect),
        spec("kick", "Disconnect a player with a reason.", kick),
        spec(
            "check_permission",
            "Whether a player has a permission node (allow, deny or unset).",
            check_permission,
        ),
        spec(
            "permission_groups",
            "List configured permission groups.",
            groups,
        ),
        spec(
            "set_combat",
            "Switch a player's combat mechanics.",
            set_combat,
        ),
        spec(
            "send_message",
            "Send a chat message to one player or everyone.",
            send_message,
        ),
        spec(
            "send_title",
            "Show a title and subtitle on a player's screen.",
            send_title,
        ),
    ]
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every tool shares the `spec` runner signature"
)]
fn list(server: &Server<'_>, _: PlayerId, _: NoInput) -> Result<Outcome, String> {
    let lines: Vec<String> = server
        .players()
        .iter()
        .map(|info| {
            format!(
                "{} in {} at {:.1} {:.1} {:.1}, health {:.1}{}",
                info.name,
                info.world,
                info.position.x,
                info.position.y,
                info.position.z,
                info.health,
                if info.bot { " (bot)" } else { "" }
            )
        })
        .collect();
    Ok(Outcome::Done(if lines.is_empty() {
        "nobody is online".to_owned()
    } else {
        lines.join("\n")
    }))
}

fn info(server: &Server<'_>, caller: PlayerId, input: PlayerInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let at = location(server, player)?;
    Ok(Outcome::Done(format!(
        "{} in {} at {:.1} {:.1} {:.1}; health {:.1}/{:.1}; food {}; game mode {:?}; holding {} \
         (hotbar slot {}); may fly {}; resource pack {}; ready {}; groups {}; combat {:?}",
        server.player_name(player).into_result()?,
        at.world,
        at.x,
        at.y,
        at.z,
        server.health(player).into_result()?,
        server.max_health(player).into_result()?,
        server.food_level(player).into_result()?,
        server.game_mode(player).into_result()?,
        server.held_item(player).into_result()?,
        server.held_slot(player).into_result()?,
        server.allow_flight(player).into_result()?,
        server.player_uses_resource_pack(player).into_result()?,
        server.player_ready(player),
        server
            .permission_groups(player)
            .into_result()?
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        server.combat_profile(player).into_result()?.style,
    )))
}

fn teleport(
    server: &Server<'_>,
    caller: PlayerId,
    input: TeleportInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let at = location(server, player)?;
    let world = input.world.map_or(at.world, Into::into);
    let reply = format!("teleported to {world} {} {} {}", input.x, input.y, input.z);
    server
        .teleport_to(
            player,
            Location {
                world,
                x: input.x,
                y: input.y,
                z: input.z,
                yaw: at.yaw,
                pitch: at.pitch,
            },
        )
        .into_result()?;
    Ok(Outcome::Done(reply))
}

fn set_game_mode(
    server: &Server<'_>,
    caller: PlayerId,
    input: GameModeInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let mode = input.mode.game_mode();
    server.set_game_mode(player, mode).into_result()?;
    Ok(Outcome::Done(format!("game mode set to {mode:?}")))
}

fn set_health(
    server: &Server<'_>,
    caller: PlayerId,
    input: HealthInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server.set_health(player, input.health).into_result()?;
    Ok(Outcome::Done("health set".to_owned()))
}

fn set_food(server: &Server<'_>, caller: PlayerId, input: FoodInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .set_food(player, input.food, input.saturation)
        .into_result()?;
    Ok(Outcome::Done("food set".to_owned()))
}

fn give_experience(
    server: &Server<'_>,
    caller: PlayerId,
    input: ExperienceInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    if input.points != 0 {
        server.give_experience(player, input.points).into_result()?;
    }
    if input.levels != 0 {
        server.give_levels(player, input.levels).into_result()?;
    }
    Ok(Outcome::Done("experience changed".to_owned()))
}

fn add_effect(
    server: &Server<'_>,
    caller: PlayerId,
    input: EffectInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let effect = Effect::new(&input.effect, input.duration_ticks, input.amplifier);
    let changed = server.add_effect(player, effect).into_result()?;
    Ok(Outcome::Done(if changed {
        format!("{} added", input.effect)
    } else {
        format!("{} unchanged (already stronger or immune)", input.effect)
    }))
}

fn kick(server: &Server<'_>, caller: PlayerId, input: KickInput) -> Result<Outcome, String> {
    let player = target(server, caller, Some(&input.player))?;
    server
        .kick(player, input.reason.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("{} kicked", input.player)))
}

fn send_message(
    server: &Server<'_>,
    caller: PlayerId,
    input: MessageInput,
) -> Result<Outcome, String> {
    let Some(name) = input.player.as_deref() else {
        server.broadcast(input.text.as_str().into());
        return Ok(Outcome::Done("sent to everyone".to_owned()));
    };
    let player = target(server, caller, Some(name))?;
    server
        .send_message(player, input.text.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("sent to {name}")))
}

fn send_title(server: &Server<'_>, caller: PlayerId, input: TitleInput) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    server
        .send_title(
            player,
            input.title.as_str().into(),
            input.subtitle.as_str().into(),
            input.fade_in,
            input.stay,
            input.fade_out,
        )
        .into_result()?;
    Ok(Outcome::Done("title shown".to_owned()))
}

fn check_permission(
    server: &Server<'_>,
    caller: PlayerId,
    input: PermissionInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    let value = server
        .permission(player, input.node.as_str().into())
        .into_result()?;
    Ok(Outcome::Done(format!("{}: {value:?}", input.node)))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every tool shares the `spec` runner signature"
)]
fn groups(server: &Server<'_>, _: PlayerId, _: NoInput) -> Result<Outcome, String> {
    let names: Vec<String> = server
        .group_names()
        .iter()
        .map(ToString::to_string)
        .collect();
    Ok(Outcome::Done(names.join(", ")))
}

fn set_combat(
    server: &Server<'_>,
    caller: PlayerId,
    input: CombatInput,
) -> Result<Outcome, String> {
    let player = target(server, caller, input.player.as_deref())?;
    match input.preset {
        CombatPreset::Modern => server.set_combat_profile(player, CombatProfile::modern()),
        CombatPreset::Classic => server.set_combat_profile(player, CombatProfile::classic()),
        CombatPreset::Default => server.reset_combat_profile(player),
    }
    .into_result()?;
    Ok(Outcome::Done("combat changed".to_owned()))
}
