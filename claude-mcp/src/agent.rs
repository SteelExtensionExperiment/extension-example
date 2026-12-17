//! Talks to the Claude API off the tick thread and runs tool calls on the tick.

use std::sync::{Mutex, OnceLock, PoisonError};

use anthropic::Client;
use anthropic::types::messages::{
    CacheControl, CacheControlEphemeral, Message, MessageCreateParams, MessageParam, OutputConfig,
    StopReason, ToolResultBlockParam,
};
use steel_extension_api::text::Text;
use steel_extension_api::{PlayerId, Server, log, scheduler};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

use crate::state::{Settings, state};
use crate::tools;

/// Hard limit on output per request (thinking + text). Below the SDK's 21 333-token
/// non-streaming ceiling, so replies need no streaming.
const MAX_TOKENS: i64 = 16_000;
/// Tool rounds per player message before Claude is stopped.
const MAX_TOOL_ROUNDS: usize = 25;
/// Tokio worker threads; requests are I/O bound.
const WORKER_THREADS: usize = 2;

const SYSTEM_PROMPT: &str = "You are Claude, chatting with a player inside a Minecraft server \
(Steel). Your replies are shown in Minecraft chat: plain text only, no Markdown, keep them \
short. You can inspect and change the server with the given tools. The player you talk to is \
the default target of player tools. Most tools are not loaded yet: search for them by what \
you want to do (e.g. \"give item\", \"fill blocks\", \"create world\"). Ask a question back \
when a request is unclear. \
Coordinates are block coordinates; world keys look like `domain:world`.";

/// Prefix of every chat line Claude sends.
const PREFIX: &str = "[Claude] ";
const PREFIX_COLOR: &str = "aqua";
const REPLY_COLOR: &str = "white";
const ERROR_COLOR: &str = "red";

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
static CLIENT: OnceLock<Client> = OnceLock::new();

/// Starts the runtime and reads `ANTHROPIC_API_KEY`.
///
/// # Errors
/// When the runtime cannot start or the API key is missing.
pub fn start() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .thread_name("claude-mcp")
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the Claude runtime: {error}"))?;
    *RUNTIME.lock().unwrap_or_else(PoisonError::into_inner) = Some(runtime);
    let client = Client::from_env().map_err(|error| format!("Claude API client: {error}"))?;
    let _ = CLIENT.set(client);
    Ok(())
}

/// Whether an API key was found at startup.
pub fn ready() -> bool {
    CLIENT.get().is_some()
}

/// Drops the runtime without waiting for running replies.
pub fn stop() {
    if let Some(runtime) = RUNTIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        runtime.shutdown_background();
    }
}

/// Runs `job` at the start of the next server tick and returns its result.
///
/// # Errors
/// When the server shut down before the job ran.
pub async fn on_tick<T: Send + 'static>(
    job: impl FnOnce(&Server<'_>) -> T + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = oneshot::channel();
    scheduler::run_later(1, move |server| {
        let _ = sender.send(job(server));
    });
    receiver
        .await
        .map_err(|_| "the server stopped before the action ran".to_owned())
}

/// Sends `text` to `player` as Claude, one chat message per line.
pub fn send(server: &Server<'_>, player: PlayerId, text: &str, color: &str) {
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let message = Text::new(PREFIX)
            .color(PREFIX_COLOR)
            .append(Text::new(line).color(color))
            .to_json();
        let _ = server.send_message(player, message.as_str().into());
    }
}

/// Starts answering `text` in the player's session. Called on the tick thread.
///
/// # Errors
/// When no session is open or a reply is still running.
pub fn submit(player: PlayerId, text: String) -> Result<(), String> {
    let client = CLIENT.get().ok_or("Claude has no API key")?.clone();
    let runtime = RUNTIME.lock().unwrap_or_else(PoisonError::into_inner);
    let runtime = runtime.as_ref().ok_or("Claude is shutting down")?;
    let mut state = state();
    let settings = state.settings(player.uuid());
    let session = state
        .sessions
        .get_mut(&player.uuid())
        .ok_or("no open session, start one with /claude")?;
    if session.running.is_some() {
        return Err("Claude is still answering, please wait".to_owned());
    }
    let mut history = std::mem::take(&mut session.history);
    let before = history.len();
    history.push(MessageParam::user(text));
    let task = runtime.spawn(async move {
        let (history, reply) = converse(&client, player, settings, history).await;
        finish(player, history, before, reply).await;
    });
    session.running = Some(task.abort_handle());
    Ok(())
}

/// Hands the history back to the session and shows the reply. On an error the history is
/// rolled back to `before` this message, so the conversation stays valid.
async fn finish(
    player: PlayerId,
    mut history: Vec<MessageParam>,
    before: usize,
    reply: Result<String, String>,
) {
    let (text, color) = match reply {
        Ok(text) => (text, REPLY_COLOR),
        Err(error) => {
            history.truncate(before);
            (error, ERROR_COLOR)
        }
    };
    {
        let mut state = state();
        let Some(session) = state.sessions.get_mut(&player.uuid()) else {
            return;
        };
        session.running = None;
        session.history = history;
    }
    let _ = on_tick(move |server| send(server, player, &text, color)).await;
}

/// One player message: calls Claude until it stops asking for tools. Returns the
/// conversation so far and the final text.
async fn converse(
    client: &Client,
    player: PlayerId,
    settings: Settings,
    history: Vec<MessageParam>,
) -> (Vec<MessageParam>, Result<String, String>) {
    let mut params = MessageCreateParams::new(settings.model.model(), history, MAX_TOKENS)
        .system(SYSTEM_PROMPT)
        .output_config(OutputConfig::new().effort(settings.effort.level()))
        // Automatic caching: the breakpoint follows the end of the conversation, so tools,
        // system prompt and earlier turns are read from cache on later requests.
        .cache_control(CacheControl::from(CacheControlEphemeral::new()));
    match tools::definitions() {
        Ok(tools) => params.tools = Some(tools),
        Err(error) => return (params.messages, Err(error)),
    }
    for _ in 0..MAX_TOOL_ROUNDS {
        let reply = match client.messages().create(&params).await {
            Ok(reply) => reply,
            Err(error) => return (params.messages, Err(format!("Claude API error: {error}"))),
        };
        let usage = &reply.usage;
        log::debug(format!(
            "request: {} input, {} cache read, {} cache write, {} output tokens",
            usage.input_tokens,
            usage.cache_read_input_tokens.unwrap_or_default(),
            usage.cache_creation_input_tokens.unwrap_or_default(),
            usage.output_tokens
        ));
        if reply.stop_reason != Some(StopReason::ToolUse) {
            let text = reply.text();
            return (params.add_message(reply).messages, Ok(text));
        }
        let results = run_tools(player, &reply).await;
        params = params
            .add_message(reply)
            .add_message(MessageParam::user(results));
    }
    (
        params.messages,
        Err(format!(
            "stopped after {MAX_TOOL_ROUNDS} tool rounds; tell Claude how to continue"
        )),
    )
}

async fn run_tools(player: PlayerId, reply: &Message) -> Vec<ToolResultBlockParam> {
    let mut results = Vec::new();
    for call in reply.tool_uses() {
        let name = call.name.clone();
        let input = call.input.clone();
        let outcome = tools::run(player, name, input).await;
        results.push(match outcome {
            Ok(text) => call.result(text),
            Err(error) => call.error_result(error),
        });
    }
    results
}
