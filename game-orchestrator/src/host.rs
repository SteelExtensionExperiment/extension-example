//! Shared runtime state and the host calls that deliver messages.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use steel_extension_api::{Server, players::Uuid, text};

use crate::{
    access::TICKS_PER_SECOND,
    orchestrator::{CountdownTitle, Notice, Orchestrator},
};

static STATE: OnceLock<Mutex<Orchestrator>> = OnceLock::new();

const NOT_READY: &str = "the game orchestrator is not ready";

/// A countdown title stays for one second, so the next second replaces it without a gap.
#[expect(clippy::cast_possible_truncation, reason = "TICKS_PER_SECOND is 20")]
const COUNTDOWN_TITLE_STAY_TICKS: i32 = TICKS_PER_SECOND as i32;
const COUNTDOWN_TITLE_FADE_OUT_TICKS: i32 = 10;

pub(crate) fn install(orchestrator: Orchestrator) -> Result<(), String> {
    STATE
        .set(Mutex::new(orchestrator))
        .map_err(|_| "the game orchestrator is already initialized".to_owned())
}

fn lock() -> Result<MutexGuard<'static, Orchestrator>, String> {
    let state = STATE.get().ok_or_else(|| NOT_READY.to_owned())?;
    Ok(state.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Runs `action` on the state. The lock is released before this returns, so callers send
/// messages and emit actions only afterwards.
pub(crate) fn with<R>(action: impl FnOnce(&mut Orchestrator) -> R) -> Result<R, String> {
    Ok(action(&mut *lock()?))
}

/// Sends legacy-formatted text (`&` color codes) to an online player; offline players are
/// skipped.
pub(crate) fn tell(server: &Server<'_>, player: Uuid, message: &str) {
    let Some(id) = Option::from(server.player_by_uuid(player)) else {
        return;
    };
    let _ = server.send_message(id, text::legacy(message).to_json().as_str().into());
}

pub(crate) fn deliver(server: &Server<'_>, notices: Vec<Notice>) {
    for notice in notices {
        tell(server, notice.to, &format!("&e{}", notice.text));
    }
}

/// Shows each second of a fill-wait countdown as a title; offline players are skipped.
pub(crate) fn show_countdown(server: &Server<'_>, titles: Vec<CountdownTitle>) {
    for countdown in titles {
        let Some(id) = Option::from(server.player_by_uuid(countdown.to)) else {
            continue;
        };
        let title = format!(
            r#"{{"text":"{}","color":"yellow","bold":true}}"#,
            countdown.seconds
        );
        let subtitle = format!("{} starts", countdown.game_type);
        let _ = server.send_title(
            id,
            title.as_str().into(),
            subtitle.as_str().into(),
            0,
            COUNTDOWN_TITLE_STAY_TICKS,
            COUNTDOWN_TITLE_FADE_OUT_TICKS,
        );
    }
}
