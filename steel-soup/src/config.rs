//! `config.toml` settings for `steel-soup`.

use serde::Deserialize;

/// Default health restored per mushroom stew (3.5 hearts).
pub const DEFAULT_HEAL_AMOUNT: f32 = 7.0;
/// Default hunger restored when already at full health (3.5 shanks).
pub const DEFAULT_FOOD_AMOUNT: i32 = 7;
/// Default saturation applied when feeding (matches vanilla mushroom stew).
pub const DEFAULT_SATURATION: f32 = 7.2;

/// Soup-healing settings. Every key is optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Health points restored when the player is below max health (`2.0` = 1 heart).
    pub heal_amount: f32,
    /// Food points restored when the player is at max health and hungry (`2` = 1 shank).
    pub food_amount: i32,
    /// Saturation set when restoring food (clamped by the server to the resulting food level).
    pub saturation: f32,
    /// Whether right-clicking mushroom stew in the off-hand also triggers soup healing.
    pub allow_offhand: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            heal_amount: DEFAULT_HEAL_AMOUNT,
            food_amount: DEFAULT_FOOD_AMOUNT,
            saturation: DEFAULT_SATURATION,
            allow_offhand: true,
        }
    }
}

impl Config {
    /// Parses and validates `config.toml` contents.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        if !config.heal_amount.is_finite() || config.heal_amount <= 0.0 {
            return Err("heal_amount must be a finite positive number".into());
        }
        if config.food_amount <= 0 {
            return Err("food_amount must be positive".into());
        }
        if !config.saturation.is_finite() || config.saturation < 0.0 {
            return Err("saturation must be finite and non-negative".into());
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_uses_defaults() {
        let config = Config::from_toml("");
        assert_eq!(config, Ok(Config::default()));
    }

    #[test]
    fn custom_values_parse() {
        let config = Config::from_toml(
            r"
            heal_amount = 8.0
            food_amount = 6
            saturation = 5.0
            allow_offhand = false
            ",
        );
        assert_eq!(
            config,
            Ok(Config {
                heal_amount: 8.0,
                food_amount: 6,
                saturation: 5.0,
                allow_offhand: false,
            })
        );
    }

    #[test]
    fn rejects_invalid_values() {
        assert!(Config::from_toml("heal_amount = 0.0").is_err());
        assert!(Config::from_toml("heal_amount = -2.0").is_err());
        assert!(Config::from_toml("food_amount = 0").is_err());
        assert!(Config::from_toml("saturation = -1.0").is_err());
        assert!(Config::from_toml("unknown_key = true").is_err());
    }
}
