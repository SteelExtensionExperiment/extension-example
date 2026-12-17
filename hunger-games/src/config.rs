//! `config.toml` settings.
use serde::Deserialize;

use crate::timeline::Schedule;

/// One chunk section (16 x 16 x 16 blocks) per tick.
const DEFAULT_SCAN_BLOCKS_PER_TICK: usize = 4096;
/// Upper bound so a scan never stalls a tick, whatever the config says.
const MAX_SCAN_BLOCKS_PER_TICK: usize = 65_536;
const DEFAULT_PVP_GRACE_SECONDS: u32 = 30;
const DEFAULT_GAME_TYPE: &str = "hungergames";
/// 7 minutes.
const DEFAULT_BORDER_FIRST_SHRINK_SECONDS: u32 = 420;
/// 5 minutes.
const DEFAULT_BORDER_SHRINK_INTERVAL_SECONDS: u32 = 300;
const DEFAULT_BORDER_SHRINK_BLOCKS: u32 = 10;
const DEFAULT_BORDER_SHRINK_SECONDS: u32 = 60;
const DEFAULT_BORDER_WARNING_SECONDS: u32 = 20;
/// Server ticks per second.
const TICKS_PER_SECOND: u64 = 20;

/// Hunger games settings. Every key is optional.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Blocks `/hg chests find` reads per scan and tick. From 1 to [`MAX_SCAN_BLOCKS_PER_TICK`].
    pub scan_blocks_per_tick: usize,
    /// arena-manager game type whose matches get the grace period and the shrinking border.
    pub game_type: String,
    /// Seconds after a match starts in which players cannot hurt each other. 0 disables it.
    pub pvp_grace_seconds: u32,
    /// Seconds from the match start to the first border move.
    pub border_first_shrink_seconds: u32,
    /// Seconds from one border move start to the next.
    pub border_shrink_interval_seconds: u32,
    /// Blocks the border side length loses per move. 0 keeps the border.
    pub border_shrink_blocks: u32,
    /// Seconds one border move takes.
    pub border_shrink_seconds: u32,
    /// Seconds before each border move that players are warned.
    pub border_warning_seconds: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scan_blocks_per_tick: DEFAULT_SCAN_BLOCKS_PER_TICK,
            game_type: DEFAULT_GAME_TYPE.to_owned(),
            pvp_grace_seconds: DEFAULT_PVP_GRACE_SECONDS,
            border_first_shrink_seconds: DEFAULT_BORDER_FIRST_SHRINK_SECONDS,
            border_shrink_interval_seconds: DEFAULT_BORDER_SHRINK_INTERVAL_SECONDS,
            border_shrink_blocks: DEFAULT_BORDER_SHRINK_BLOCKS,
            border_shrink_seconds: DEFAULT_BORDER_SHRINK_SECONDS,
            border_warning_seconds: DEFAULT_BORDER_WARNING_SECONDS,
        }
    }
}

impl Config {
    /// Parses and validates the file contents.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        if !(1..=MAX_SCAN_BLOCKS_PER_TICK).contains(&config.scan_blocks_per_tick) {
            return Err(format!(
                "scan_blocks_per_tick must be from 1 to {MAX_SCAN_BLOCKS_PER_TICK}"
            ));
        }
        if config.border_shrink_blocks > 0 {
            if config.border_warning_seconds >= config.border_shrink_interval_seconds {
                return Err(
                    "border_warning_seconds must be below border_shrink_interval_seconds".into(),
                );
            }
            if config.border_warning_seconds > config.border_first_shrink_seconds {
                return Err(
                    "border_warning_seconds must be at most border_first_shrink_seconds".into(),
                );
            }
            if config.border_shrink_seconds > config.border_shrink_interval_seconds {
                return Err(
                    "border_shrink_seconds must be at most border_shrink_interval_seconds".into(),
                );
            }
        }
        Ok(config)
    }

    pub fn schedule(&self) -> Schedule {
        let ticks = |seconds: u32| u64::from(seconds) * TICKS_PER_SECOND;
        Schedule {
            grace: ticks(self.pvp_grace_seconds),
            first_shrink: ticks(self.border_first_shrink_seconds),
            shrink_interval: ticks(self.border_shrink_interval_seconds),
            warning: ticks(self.border_warning_seconds),
            shrink_duration: ticks(self.border_shrink_seconds),
            shrink_blocks: self.border_shrink_blocks,
        }
    }
}
