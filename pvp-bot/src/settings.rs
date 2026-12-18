//! Configuration and runtime settings for the PvP bot extension.

use serde::Deserialize;
use steel_extension_api::players::CombatProfile;

/// How the bot behaves while being comboed by a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComboMode {
    /// Bot stops attacking while in a combo (pure combo-holding practice).
    #[default]
    NoHit,
    /// Bot keeps attacking with reduced reach while in a combo (spacing practice).
    ReducedReach,
    /// Bot attacks normally even during a combo.
    Normal,
}

impl ComboMode {
    /// Display name used in chat feedback.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoHit => "no_hit",
            Self::ReducedReach => "reduced_reach",
            Self::Normal => "normal",
        }
    }
}

/// High-level combat style serialized from `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotCombatStyle {
    /// Classic MC 1.8.8 combat profile.
    #[default]
    Classic,
    /// Modern Minecraft combat profile.
    Modern,
}

impl BotCombatStyle {
    /// Converts to the Steel extension API [`CombatProfile`] preset.
    #[must_use]
    pub const fn to_profile(self) -> CombatProfile {
        match self {
            Self::Classic => CombatProfile::classic(),
            Self::Modern => CombatProfile::modern(),
        }
    }

    /// Display name used in chat feedback.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Modern => "modern",
        }
    }
}

/// Configurable PvP bot settings (mirrors `PvPBotPlugin1.8` `BotSettings`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BotSettings {
    /// Default display name when spawning without an explicit name.
    pub bot_name: String,
    /// Normal melee reach in blocks (`3.0` default).
    pub reach: f64,
    /// Target click rate in clicks per second (`10.0` default).
    pub cps: f64,
    /// Maximum target acquisition radius in blocks (`30.0` default).
    pub search_radius: f64,
    /// Distance within which the bot visibly swings its arm (`4.5` default).
    pub swing_range: f64,
    /// Whether the bot automatically heals back to max health.
    pub immortal: bool,
    /// Whether bot hits deal real HP damage (`false` = 0.0 damage, full knockback).
    pub deal_damage: bool,
    /// Whether the bot keeps sprinting forward while being comboed.
    pub sprint_during_combo: bool,
    /// Whether the bot performs brief W-tap sprint resets after landing hits.
    pub w_tap: bool,
    /// Whether the bot strafes left/right while fighting.
    pub strafe: bool,
    /// Training mode: disables strafing and jumping while the bot is in a combo.
    pub training: bool,
    /// Item key equipped in the bot's main hand (`minecraft:diamond_sword` default).
    pub weapon: String,
    /// Simulated round-trip ping in milliseconds (`50` default).
    pub ping_ms: u32,
    /// Random ping jitter in milliseconds (`10` default).
    pub ping_jitter_ms: u32,
    /// Number of consecutive hits taken before entering combo state (`2` default).
    pub combo_threshold: u32,
    /// Behavior while in combo state.
    pub combo_mode: ComboMode,
    /// Reach used when `combo_mode == ComboMode::ReducedReach` (`2.2` default).
    pub combo_reach: f64,
    /// Time in milliseconds without taking a hit before combo resets (`1200` default).
    pub combo_reset_time_ms: u64,
    /// Combat profile preset applied to newly spawned bots.
    pub combat_style: BotCombatStyle,
}

impl Default for BotSettings {
    fn default() -> Self {
        Self {
            bot_name: "PvPBot".to_owned(),
            reach: 3.0,
            cps: 10.0,
            search_radius: 30.0,
            swing_range: 4.5,
            immortal: true,
            deal_damage: false,
            sprint_during_combo: true,
            w_tap: true,
            strafe: true,
            training: false,
            weapon: "minecraft:diamond_sword".to_owned(),
            ping_ms: 50,
            ping_jitter_ms: 10,
            combo_threshold: 2,
            combo_mode: ComboMode::NoHit,
            combo_reach: 2.2,
            combo_reset_time_ms: 1200,
            combat_style: BotCombatStyle::Classic,
        }
    }
}

impl BotSettings {
    /// Parses `config.toml`, returning defaults for an empty file.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        toml::from_str(text).map_err(|error| error.to_string())
    }
}
