//! Instant mushroom stew healing and feeding extension for Steel.

mod config;

use std::sync::OnceLock;

use steel_extension_api::{
    ApiResultExt as _, ExtensionContext, Hooks,
    events::{EventPriority, Hand, InteractAction, InteractEvent},
    items::ItemSpec,
    log,
};

use crate::config::Config;

const MUSHROOM_STEW: &str = "minecraft:mushroom_stew";
const BOWL: &str = "minecraft:bowl";
const MAX_FOOD_LEVEL: i32 = 20;
const OFFHAND_SLOT: i32 = 40;

static CONFIG: OnceLock<Config> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq)]
enum SoupEffect {
    Heal(f32),
    Feed { food: i32, saturation: f32 },
}

fn decide_soup_effect(
    health: f32,
    max_health: f32,
    food_level: i32,
    config: &Config,
) -> Option<SoupEffect> {
    if health <= 0.0 {
        return None;
    }
    if health < max_health {
        return Some(SoupEffect::Heal(
            (health + config.heal_amount).min(max_health),
        ));
    }
    if food_level < MAX_FOOD_LEVEL {
        return Some(SoupEffect::Feed {
            food: (food_level + config.food_amount).min(MAX_FOOD_LEVEL),
            saturation: config.saturation,
        });
    }
    None
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "export_extension! requires a fallible pre_init entrypoint"
)]
fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_interact_with(EventPriority::Normal, true, handle_interact);
    Ok(())
}

fn init(context: ExtensionContext<'_>) -> Result<(), String> {
    let config = Config::from_toml(context.config().as_str())
        .map_err(|error| format!("invalid config.toml: {error}"))?;
    CONFIG
        .set(config)
        .map_err(|_| "steel-soup was initialized twice".to_owned())
}

fn handle_interact(event: &mut InteractEvent<'_>) {
    if !matches!(
        event.action(),
        InteractAction::RightClickAir | InteractAction::RightClickBlock
    ) {
        return;
    }
    if event.item().as_str() != MUSHROOM_STEW {
        return;
    }
    let Some(config) = CONFIG.get() else {
        return;
    };
    let hand = event.hand();
    if hand == Hand::OffHand && !config.allow_offhand {
        return;
    }

    if let Err(error) = try_consume_soup(event, hand, config) {
        log::warn(format!("failed to apply soup healing: {error}"));
    }
}

fn try_consume_soup(
    event: &mut InteractEvent<'_>,
    hand: Hand,
    config: &Config,
) -> Result<(), String> {
    let server = event.server();
    let player = event.player();

    let health = server.health(player).into_result()?;
    let max_health = server.max_health(player).into_result()?;
    let food_level = server.food_level(player).into_result()?;

    let Some(effect) = decide_soup_effect(health, max_health, food_level, config) else {
        return Ok(());
    };

    let slot = match hand {
        Hand::MainHand => server.held_slot(player).into_result()?,
        Hand::OffHand => OFFHAND_SLOT,
    };

    match effect {
        SoupEffect::Heal(new_health) => server.set_health(player, new_health).into_result()?,
        SoupEffect::Feed { food, saturation } => {
            server.set_food(player, food, saturation).into_result()?;
        }
    }

    server
        .set_slot(player, slot, ItemSpec::new(BOWL))
        .into_result()?;
    event.set_cancelled(true);
    Ok(())
}

steel_extension_api::export_extension! {
    depends: [],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heals_when_below_max_health_and_clamps_to_max() {
        let config = Config::default();
        assert_eq!(
            decide_soup_effect(10.0, 20.0, 10, &config),
            Some(SoupEffect::Heal(17.0))
        );
        assert_eq!(
            decide_soup_effect(16.0, 20.0, 10, &config),
            Some(SoupEffect::Heal(20.0))
        );
        assert_eq!(
            decide_soup_effect(20.0, 24.0, 20, &config),
            Some(SoupEffect::Heal(24.0))
        );
    }

    #[test]
    fn feeds_when_at_max_health_and_hungry() {
        let config = Config::default();
        assert_eq!(
            decide_soup_effect(20.0, 20.0, 10, &config),
            Some(SoupEffect::Feed {
                food: 17,
                saturation: config.saturation,
            })
        );
        assert_eq!(
            decide_soup_effect(20.0, 20.0, 18, &config),
            Some(SoupEffect::Feed {
                food: MAX_FOOD_LEVEL,
                saturation: config.saturation,
            })
        );
    }

    #[test]
    fn does_nothing_when_full_or_dead() {
        let config = Config::default();
        assert_eq!(decide_soup_effect(20.0, 20.0, 20, &config), None);
        assert_eq!(decide_soup_effect(0.0, 20.0, 10, &config), None);
    }
}
