//! Tools Claude may call. Every tool runs on the tick thread with the chatting player as
//! default target; their results and errors go back to Claude as text.

mod blocks;
mod domains;
mod effects;
mod entities;
mod hud;
mod inventory;
mod players;
mod templates;
mod world;

use std::sync::OnceLock;

use anthropic::types::messages::{
    Tool, ToolInputSchema, ToolSearchToolBm25_20251119, ToolSearchToolBm25_20251119Type, ToolUnion,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use steel_extension_api::events::Location;
use steel_extension_api::{ApiResultExt, Operation, OperationState, PlayerId, Server};

use crate::agent::on_tick;

/// Ticks to wait for a world or domain operation before giving up (one minute).
const OPERATION_TIMEOUT_TICKS: u32 = 1200;

/// What a tool produced on the tick.
pub enum Outcome {
    Done(String),
    /// A world operation still running; `String` is reported once it is ready.
    Pending(Operation, String),
}

type Runner = Box<dyn Fn(&Server<'_>, PlayerId, Value) -> Result<Outcome, String> + Send + Sync>;

pub struct Spec {
    name: &'static str,
    description: &'static str,
    schema: Value,
    run: Runner,
}

/// Declares a tool whose input is `T`.
fn spec<T: JsonSchema + DeserializeOwned + 'static>(
    name: &'static str,
    description: &'static str,
    run: fn(&Server<'_>, PlayerId, T) -> Result<Outcome, String>,
) -> Spec {
    Spec {
        name,
        description,
        schema: schemars::schema_for!(T).to_value(),
        run: Box::new(move |server, player, input| {
            let input = serde_json::from_value(input).map_err(|error| error.to_string())?;
            run(server, player, input)
        }),
    }
}

fn specs() -> &'static [Spec] {
    static SPECS: OnceLock<Vec<Spec>> = OnceLock::new();
    SPECS.get_or_init(|| {
        [
            players::specs(),
            inventory::specs(),
            world::specs(),
            blocks::specs(),
            domains::specs(),
            templates::specs(),
            entities::specs(),
            effects::specs(),
            hud::specs(),
        ]
        .into_iter()
        .flatten()
        .collect()
    })
}

/// Tools sent in full with every request; all others are found through tool search.
const ALWAYS_LOADED: [&str; 2] = ["list_players", "player_info"];

/// Tool declarations for the Messages API: the tool search tool plus every game tool.
/// Game tools outside [`ALWAYS_LOADED`] are deferred, so their definitions only enter the
/// context once Claude searches for them. This keeps each request small enough for low
/// input-token rate limits.
///
/// # Errors
/// When a derived schema is not a valid tool input schema.
pub fn definitions() -> Result<Vec<ToolUnion>, String> {
    let search = ToolSearchToolBm25_20251119::new(
        ToolSearchToolBm25_20251119Type::ToolSearchToolBm25_20251119,
    );
    let mut tools = vec![ToolUnion::from(search)];
    for spec in specs() {
        let schema = ToolInputSchema::try_from(spec.schema.clone())
            .map_err(|error| format!("tool {}: {error}", spec.name))?;
        let tool = Tool::new(spec.name, schema)
            .description(spec.description)
            .defer_loading(!ALWAYS_LOADED.contains(&spec.name));
        tools.push(tool.into());
    }
    Ok(tools)
}

/// Runs a tool call on the tick and waits for world operations it started.
pub async fn run(player: PlayerId, name: String, input: Value) -> Result<String, String> {
    let outcome = on_tick(move |server| {
        let spec = specs()
            .iter()
            .find(|spec| spec.name == name)
            .ok_or_else(|| format!("unknown tool {name}"))?;
        (spec.run)(server, player, input)
    })
    .await??;
    match outcome {
        Outcome::Done(text) => Ok(text),
        Outcome::Pending(operation, text) => wait(operation).await.map(|()| text),
    }
}

async fn wait(operation: Operation) -> Result<(), String> {
    for _ in 0..OPERATION_TIMEOUT_TICKS {
        let status =
            on_tick(move |server| server.operation_status(operation).into_result()).await??;
        match status.state {
            OperationState::Pending => {}
            OperationState::Ready => return Ok(()),
            OperationState::Failed => return Err(status.value.to_string()),
        }
    }
    Err("the operation is still running; check again later".to_owned())
}

/// The named player, or the chatting player when `name` is `None`.
fn target(server: &Server<'_>, caller: PlayerId, name: Option<&str>) -> Result<PlayerId, String> {
    let Some(name) = name else {
        return Ok(caller);
    };
    Option::from(server.player_by_name(name.into())).ok_or_else(|| format!("{name} is not online"))
}

/// The given world key, or the chatting player's world.
fn world_key(
    server: &Server<'_>,
    caller: PlayerId,
    world: Option<String>,
) -> Result<String, String> {
    match world {
        Some(world) => Ok(world),
        None => Ok(location(server, caller)?.world.to_string()),
    }
}

fn location(server: &Server<'_>, player: PlayerId) -> Result<Location, String> {
    server.player_location(player).into_result()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// The API rejects the whole request when one tool schema is invalid or a name repeats.
    #[test]
    fn every_tool_has_a_valid_schema_and_a_unique_name() {
        let tools = definitions().unwrap();
        let names: HashSet<_> = specs().iter().map(|spec| spec.name).collect();
        // Plus the tool search tool.
        assert_eq!(names.len() + 1, tools.len());
        assert!(ALWAYS_LOADED.iter().all(|name| names.contains(name)));
    }
}
