//! Process-wide extension state, installed once during init.
//!
//! Plugins cannot link the host's `SyncMutex`, so this uses `std::sync::Mutex` like the other
//! extensions.
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
};

use steel_extension_api::{BlockState, PlayerId};

use crate::{
    config::Config,
    scan::ChestScan,
    selection::{PickAction, Selections},
    timeline::MatchTimeline,
};

pub struct HungerGames {
    pub config: Config,
    /// Path of `loot.toml`; held while a command loads, edits and saves it.
    loot_file: Mutex<PathBuf>,
    /// At most one running `/hg chests find` per player.
    scans: Mutex<HashMap<PlayerId, ChestScan>>,
    /// Container kind per block state seen by a scan, so each state's key is read only once.
    /// The block registry does not change while the server runs.
    container_states: Mutex<Vec<(BlockState, Option<&'static str>)>>,
    /// Armed `/hg chests set|clear ... here` per player.
    selections: Mutex<Selections<PickAction>>,
    timeline: Mutex<MatchTimeline>,
}

static HUNGER_GAMES: OnceLock<HungerGames> = OnceLock::new();

impl HungerGames {
    pub fn install(config: Config, loot_file: PathBuf) -> Result<(), String> {
        HUNGER_GAMES
            .set(Self {
                config,
                loot_file: Mutex::new(loot_file),
                scans: Mutex::new(HashMap::new()),
                container_states: Mutex::new(Vec::new()),
                selections: Mutex::new(Selections::default()),
                timeline: Mutex::new(MatchTimeline::default()),
            })
            .map_err(|_| "hungergames initialized twice".to_owned())
    }

    /// The installed state, or an error before init.
    pub fn get() -> Result<&'static Self, String> {
        HUNGER_GAMES
            .get()
            .ok_or_else(|| "hungergames is not initialized".to_owned())
    }

    pub fn loot_file(&self) -> MutexGuard<'_, PathBuf> {
        self.loot_file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Never hold this while sending messages.
    pub fn scans(&self) -> MutexGuard<'_, HashMap<PlayerId, ChestScan>> {
        self.scans.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn container_states(&self) -> MutexGuard<'_, Vec<(BlockState, Option<&'static str>)>> {
        self.container_states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Never hold this while sending messages.
    pub fn selections(&self) -> MutexGuard<'_, Selections<PickAction>> {
        self.selections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Never hold this while sending messages.
    pub fn timeline(&self) -> MutexGuard<'_, MatchTimeline> {
        self.timeline.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
