//! Global switch, per-player settings and open chat sessions.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use anthropic::types::messages::{EffortLevel, MessageParam, Model};
use steel_extension_api::players::Uuid;
use tokio::task::AbortHandle;

/// The two models players may pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelChoice {
    Opus,
    Sonnet,
}

impl ModelChoice {
    pub const NAMES: [&str; 2] = ["opus", "sonnet"];

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "opus" => Some(Self::Opus),
            "sonnet" => Some(Self::Sonnet),
            _ => None,
        }
    }

    pub const fn model(self) -> Model {
        match self {
            Self::Opus => Model::ClaudeOpus5_5,
            Self::Sonnet => Model::ClaudeSonnet5_5,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Opus => "Claude Opus 5.5",
            Self::Sonnet => "Claude Sonnet 5.5",
        }
    }
}

/// The two effort levels players may pick. Always sent explicitly, because the API
/// defaults differ per model (Opus 5.5: medium, Sonnet 5.5: high).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortChoice {
    Medium,
    High,
}

impl EffortChoice {
    pub const NAMES: [&str; 2] = ["medium", "high"];

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub const fn level(self) -> EffortLevel {
        match self {
            Self::Medium => EffortLevel::Medium,
            Self::High => EffortLevel::High,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub model: ModelChoice,
    pub effort: EffortChoice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: ModelChoice::Sonnet,
            effort: EffortChoice::Medium,
        }
    }
}

/// An open conversation. While a reply is running, the history is owned by that task.
#[derive(Default)]
pub struct Session {
    pub history: Vec<MessageParam>,
    pub running: Option<AbortHandle>,
}

impl Session {
    /// Cancels a running reply, if any.
    pub fn abort(&mut self) {
        if let Some(task) = self.running.take() {
            task.abort();
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Off at every server start; only the owner or the console turns it on.
    pub enabled: bool,
    /// Kept until restart, also without an open session.
    pub settings: HashMap<Uuid, Settings>,
    pub sessions: HashMap<Uuid, Session>,
}

impl State {
    pub fn settings(&self, player: Uuid) -> Settings {
        self.settings.get(&player).copied().unwrap_or_default()
    }

    /// Ends every session and cancels running replies; returns the affected players.
    pub fn end_all(&mut self) -> Vec<Uuid> {
        self.sessions
            .drain()
            .map(|(player, mut session)| {
                session.abort();
                player
            })
            .collect()
    }
}

pub fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}
