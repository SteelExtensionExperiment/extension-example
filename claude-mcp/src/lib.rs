//! Chat with Claude inside Steel. `/claude` opens a session; the player's chat then goes
//! to Claude, which can act on the server through the tools in [`tools`].
#![recursion_limit = "256"]

mod agent;
mod commands;
mod state;
mod tools;

use steel_extension_api::events::EventPriority;
use steel_extension_api::{ExtensionContext, Hooks, log};

use state::state;

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.enable_scheduler();
    hooks.on_commands(commands::register)?;
    hooks.on_chat_with(EventPriority::Lowest, true, |event| {
        let player = event.player();
        if !state().sessions.contains_key(&player.uuid()) {
            return;
        }
        event.set_cancelled(true);
        let text = event.message().to_string();
        let server = event.server();
        agent::send(&server, player, &format!("You: {text}"), "gray");
        if let Err(error) = agent::submit(player, text) {
            agent::send(&server, player, &error, "red");
        }
    });
    hooks.on_quit(EventPriority::Monitor, |event| {
        if let Some(mut session) = state().sessions.remove(&event.player().uuid()) {
            session.abort();
        }
    });
    hooks.on_shutdown(|_| {
        state().end_all();
        agent::stop();
    });
    Ok(())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "signature fixed by `export_extension!`"
)]
fn init(_context: ExtensionContext<'_>) -> Result<(), String> {
    if let Err(error) = agent::start() {
        log::error(format!("claude-mcp: {error}; /claude-on stays unavailable"));
    }
    Ok(())
}

steel_extension_api::export_extension!("claude-mcp", pre_init, init);
