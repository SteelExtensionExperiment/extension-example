//! `/pvpbot` operator command tree for spawning, despawning, inspecting, and tuning PvP bots.

use steel_extension_api::{
    ApiResultExt as _, Commands, Position,
    command::{Arg, CommandBuilder, Invocation, argument, literal},
};

use crate::{
    bot::PvPBot,
    settings::{BotCombatStyle, ComboMode},
    state,
};

const PERMISSION_ADMIN: &str = "pvpbot.admin";

/// Registers the `/pvpbot` command tree.
pub fn register(commands: &mut Commands<'_>) -> Result<(), String> {
    let spawn = literal("spawn")
        .permission(PERMISSION_ADMIN)
        .executes(|ctx| handle_spawn(ctx, None))
        .then(argument("name", Arg::word()).executes(|ctx| {
            let name = ctx.string("name")?;
            handle_spawn(ctx, Some(name))
        }));

    let remove = literal("remove")
        .permission(PERMISSION_ADMIN)
        .executes(handle_remove);
    let despawn = literal("despawn")
        .permission(PERMISSION_ADMIN)
        .executes(handle_remove);

    let info = literal("info")
        .permission(PERMISSION_ADMIN)
        .executes(handle_info);

    let reach = literal("reach")
        .permission(PERMISSION_ADMIN)
        .then(argument("blocks", Arg::double(0.0, 10.0)).executes(|ctx| {
            let val = ctx.double("blocks")?;
            state::update_settings(|s| s.reach = val)?;
            ctx.send(&format!("[PvPBot] Reach set to {val:.2} blocks."));
            Ok(1)
        }));

    let cps = literal("cps")
        .permission(PERMISSION_ADMIN)
        .then(argument("rate", Arg::double(0.0, 40.0)).executes(|ctx| {
            let val = ctx.double("rate")?;
            state::update_settings(|s| s.cps = val)?;
            ctx.send(&format!("[PvPBot] CPS set to {val:.1}."));
            Ok(1)
        }));

    let ping = literal("ping")
        .permission(PERMISSION_ADMIN)
        .then(
            argument("ms", Arg::integer(0, 1000))
                .executes(|ctx| {
                    let ms = ctx.integer("ms")? as u32;
                    state::update_settings(|s| s.ping_ms = ms)?;
                    ctx.send(&format!("[PvPBot] Simulated ping set to {ms} ms."));
                    Ok(1)
                })
                .then(argument("jitter", Arg::integer(0, 500)).executes(|ctx| {
                    let ms = ctx.integer("ms")? as u32;
                    let jitter = ctx.integer("jitter")? as u32;
                    state::update_settings(|s| {
                        s.ping_ms = ms;
                        s.ping_jitter_ms = jitter;
                    })?;
                    ctx.send(&format!(
                        "[PvPBot] Simulated ping set to {ms} ms (+/- {jitter} ms)."
                    ));
                    Ok(1)
                })),
        );

    let combomode = literal("combomode")
        .permission(PERMISSION_ADMIN)
        .then(literal("no_hit").executes(|ctx| set_combo_mode(ctx, ComboMode::NoHit)))
        .then(literal("reduced_reach").executes(|ctx| set_combo_mode(ctx, ComboMode::ReducedReach)))
        .then(literal("normal").executes(|ctx| set_combo_mode(ctx, ComboMode::Normal)));

    let comboreach = literal("comboreach")
        .permission(PERMISSION_ADMIN)
        .then(argument("blocks", Arg::double(0.0, 10.0)).executes(|ctx| {
            let val = ctx.double("blocks")?;
            state::update_settings(|s| s.combo_reach = val)?;
            ctx.send(&format!("[PvPBot] Combo reach set to {val:.2} blocks."));
            Ok(1)
        }));

    let immortal = literal("immortal")
        .permission(PERMISSION_ADMIN)
        .then(argument("enabled", Arg::boolean()).executes(|ctx| {
            let val = ctx.boolean("enabled")?;
            state::update_settings(|s| s.immortal = val)?;
            ctx.send(&format!("[PvPBot] Immortal set to {val}."));
            Ok(1)
        }));

    let dealdamage = literal("dealdamage")
        .permission(PERMISSION_ADMIN)
        .then(argument("enabled", Arg::boolean()).executes(|ctx| {
            let val = ctx.boolean("enabled")?;
            state::update_settings(|s| s.deal_damage = val)?;
            ctx.send(&format!("[PvPBot] Deal damage set to {val}."));
            Ok(1)
        }));

    let wtap = literal("wtap")
        .permission(PERMISSION_ADMIN)
        .then(argument("enabled", Arg::boolean()).executes(|ctx| {
            let val = ctx.boolean("enabled")?;
            state::update_settings(|s| s.w_tap = val)?;
            ctx.send(&format!("[PvPBot] W-tap set to {val}."));
            Ok(1)
        }));

    let strafe = literal("strafe")
        .permission(PERMISSION_ADMIN)
        .then(argument("enabled", Arg::boolean()).executes(|ctx| {
            let val = ctx.boolean("enabled")?;
            state::update_settings(|s| s.strafe = val)?;
            ctx.send(&format!("[PvPBot] Strafe set to {val}."));
            Ok(1)
        }));

    let training = literal("training")
        .permission(PERMISSION_ADMIN)
        .then(argument("enabled", Arg::boolean()).executes(|ctx| {
            let val = ctx.boolean("enabled")?;
            state::update_settings(|s| s.training = val)?;
            ctx.send(&format!("[PvPBot] Training mode set to {val}."));
            Ok(1)
        }));

    let style = literal("style")
        .permission(PERMISSION_ADMIN)
        .then(literal("classic").executes(|ctx| set_style(ctx, BotCombatStyle::Classic)))
        .then(literal("modern").executes(|ctx| set_style(ctx, BotCombatStyle::Modern)));

    commands.register(
        CommandBuilder::new("pvp-bot:pvpbot")
            .then(spawn)
            .then(remove)
            .then(despawn)
            .then(info)
            .then(reach)
            .then(cps)
            .then(ping)
            .then(combomode)
            .then(comboreach)
            .then(immortal)
            .then(dealdamage)
            .then(wtap)
            .then(strafe)
            .then(training)
            .then(style),
    )
}

fn handle_spawn(ctx: &Invocation<'_, '_>, custom_name: Option<String>) -> Result<i32, String> {
    let sender = ctx.player()?;
    let server = ctx.server();
    let loc = server.player_location(sender).into_result()?;
    let world = loc.world.as_str().to_owned();
    let pos = Position {
        x: loc.x,
        y: loc.y,
        z: loc.z,
    };

    let settings = state::default_settings()?;
    let base_name = match custom_name {
        Some(name) => name,
        None => server
            .player_name(sender)
            .into_result()
            .map_or_else(|_| settings.bot_name.clone(), |name| name.as_str().to_owned()),
    };
    let bot_id = server
        .spawn_bot(world.as_str().into(), base_name.as_str().into(), pos)
        .into_result()?;

    // Apply Classic/Modern combat profile and equip configured weapon.
    let profile = settings.combat_style.to_profile();
    let _ = server.set_combat_profile(bot_id, profile);
    if !settings.weapon.is_empty() && settings.weapon != "minecraft:air" {
        let _ = server.equip_item(bot_id, settings.weapon.as_str().into());
    }

    let tick = server.current_tick();
    let bot = PvPBot::new(bot_id, base_name.clone(), world, settings.clone(), None, tick);
    state::add_bot(bot)?;

    ctx.send(&format!(
        "[PvPBot] Spawned '{base_name}' (style={}, reach={:.2}, cps={:.1}, ping={}ms, combomode={}, wtap={}, strafe={}).",
        settings.combat_style.as_str(),
        settings.reach,
        settings.cps,
        settings.ping_ms,
        settings.combo_mode.as_str(),
        settings.w_tap,
        settings.strafe,
    ));
    Ok(1)
}

fn handle_remove(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let server = ctx.server();
    let bots = state::take_all_bots()?;
    let count = bots.len();
    for bot in bots {
        let _ = server.despawn_bot(bot.id);
    }
    ctx.send(&format!("[PvPBot] Removed {count} bot(s)."));
    Ok(count as i32)
}

fn handle_info(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let now_ms = ctx.server().current_tick().saturating_mul(50);
    let summary = state::format_info(now_ms)?;
    ctx.send(&summary);
    Ok(1)
}

fn set_combo_mode(ctx: &Invocation<'_, '_>, mode: ComboMode) -> Result<i32, String> {
    state::update_settings(|s| s.combo_mode = mode)?;
    ctx.send(&format!("[PvPBot] Combo mode set to {}.", mode.as_str()));
    Ok(1)
}

fn set_style(ctx: &Invocation<'_, '_>, style: BotCombatStyle) -> Result<i32, String> {
    let server = ctx.server();
    let bot_ids = state::update_settings_and_collect_ids(|s| s.combat_style = style)?;
    let profile = style.to_profile();
    for bot_id in bot_ids {
        let _ = server.set_combat_profile(bot_id, profile);
    }
    ctx.send(&format!(
        "[PvPBot] Bot combat style set to {}.",
        style.as_str()
    ));
    Ok(1)
}
