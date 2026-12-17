//! `/claude …`, `/claude-on` and `/claude-off`.

use steel_extension_api::command::{
    Arg, CommandBuilder, Invocation, SenderKind, argument, literal,
};
use steel_extension_api::{ApiResultExt, Commands, PlayerId};

use crate::agent;
use crate::state::{EffortChoice, ModelChoice, Session, state};

/// The only player who may switch Claude on and off (besides the console).
/// Matched by name by design: in offline mode anyone using this name passes.
const OWNER: &str = "Junky1425";

const DISABLED: &str = "Claude is disabled";

pub fn register(commands: &mut Commands<'_>) -> Result<(), String> {
    commands.register(
        CommandBuilder::new("claude:claude")
            .default_access()
            .executes(open)
            .then(literal("end").executes(end))
            .then(literal("reset").executes(reset))
            .then(literal("status").executes(status))
            .then(
                literal("model").then(
                    argument("model", Arg::word())
                        .suggests(|_| ModelChoice::NAMES.map(String::from).to_vec())
                        .executes(set_model),
                ),
            )
            .then(
                literal("effort").then(
                    argument("effort", Arg::word())
                        .suggests(|_| EffortChoice::NAMES.map(String::from).to_vec())
                        .executes(set_effort),
                ),
            ),
    )?;
    commands.register(
        CommandBuilder::new("claude:claude-on")
            .permission("claude.command.on")
            .default_access()
            .executes(|ctx| switch(ctx, true)),
    )?;
    commands.register(
        CommandBuilder::new("claude:claude-off")
            .permission("claude.command.off")
            .default_access()
            .executes(|ctx| switch(ctx, false)),
    )
}

fn switch(ctx: &Invocation<'_, '_>, on: bool) -> Result<i32, String> {
    let allowed = match ctx.sender() {
        SenderKind::Console => true,
        SenderKind::Player => {
            let name = ctx.server().player_name(ctx.player()?).into_result()?;
            name.as_str() == OWNER
        }
        SenderKind::Other => false,
    };
    if !allowed {
        return Err("only the server owner may do that".to_owned());
    }
    if on {
        if !agent::ready() {
            return Err("no ANTHROPIC_API_KEY was set when the server started".to_owned());
        }
        state().enabled = true;
        ctx.send("Claude is enabled; players can use /claude");
        return Ok(1);
    }
    let ended = {
        let mut state = state();
        state.enabled = false;
        state.end_all()
    };
    let server = ctx.server();
    for uuid in &ended {
        if let Some(player) = Option::from(server.player_by_uuid(*uuid)) {
            agent::send(
                &server,
                player,
                "Claude was disabled; your session ended.",
                "red",
            );
        }
    }
    ctx.send(&format!(
        "Claude is disabled; {} sessions ended",
        ended.len()
    ));
    Ok(1)
}

fn player(ctx: &Invocation<'_, '_>) -> Result<PlayerId, String> {
    if ctx.sender() != SenderKind::Player {
        return Err("only players can chat with Claude".to_owned());
    }
    ctx.player()
}

fn open(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let settings = {
        let mut state = state();
        if !state.enabled {
            return Err(DISABLED.to_owned());
        }
        if state.sessions.contains_key(&player.uuid()) {
            ctx.send("Your session is already open; just chat. /claude end closes it.");
            return Ok(0);
        }
        state.sessions.insert(player.uuid(), Session::default());
        state.settings(player.uuid())
    };
    ctx.send(&format!(
        "Session open ({}, effort {}). Your chat now goes only to Claude. /claude end closes it.",
        settings.model.label(),
        settings.effort.label()
    ));
    Ok(1)
}

fn end(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let Some(mut session) = state().sessions.remove(&player.uuid()) else {
        return Err("no open session".to_owned());
    };
    session.abort();
    ctx.send("Session closed; your chat is public again.");
    Ok(1)
}

fn reset(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let mut state = state();
    let session = state
        .sessions
        .get_mut(&player.uuid())
        .ok_or("no open session")?;
    session.abort();
    session.history.clear();
    ctx.send("Conversation cleared.");
    Ok(1)
}

fn status(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let state = state();
    let settings = state.settings(player.uuid());
    let session = match state.sessions.get(&player.uuid()) {
        None => "no session",
        Some(session) if session.running.is_some() => "session open, Claude is answering",
        Some(_) => "session open",
    };
    ctx.send(&format!(
        "Claude {}; {}, effort {}; {session}",
        if state.enabled { "enabled" } else { "disabled" },
        settings.model.label(),
        settings.effort.label()
    ));
    Ok(1)
}

fn set_model(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let name = ctx.string("model")?;
    let model = ModelChoice::parse(&name).ok_or("choose opus or sonnet")?;
    let mut state = state();
    if !state.enabled {
        return Err(DISABLED.to_owned());
    }
    state.settings.entry(player.uuid()).or_default().model = model;
    ctx.send(&format!("Model set to {}", model.label()));
    Ok(1)
}

fn set_effort(ctx: &Invocation<'_, '_>) -> Result<i32, String> {
    let player = player(ctx)?;
    let name = ctx.string("effort")?;
    let effort = EffortChoice::parse(&name).ok_or("choose medium or high")?;
    let mut state = state();
    if !state.enabled {
        return Err(DISABLED.to_owned());
    }
    state.settings.entry(player.uuid()).or_default().effort = effort;
    ctx.send(&format!("Effort set to {}", effort.label()));
    Ok(1)
}
