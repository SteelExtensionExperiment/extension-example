//! `config.toml` settings.
use serde::Deserialize;

/// One chunk section (16 x 16 x 16 blocks) per tick.
const DEFAULT_SCAN_BLOCKS_PER_TICK: usize = 4096;
/// Upper bound so a scan never stalls a tick, whatever the config says.
const MAX_SCAN_BLOCKS_PER_TICK: usize = 65_536;

/// Hunger games settings. Every key is optional.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Blocks `/hg chests find` reads per scan and tick. From 1 to [`MAX_SCAN_BLOCKS_PER_TICK`].
    pub scan_blocks_per_tick: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scan_blocks_per_tick: DEFAULT_SCAN_BLOCKS_PER_TICK,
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
        Ok(config)
    }
}
