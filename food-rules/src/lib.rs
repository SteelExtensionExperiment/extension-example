//! Adds a game rule for player food exhaustion.

use steel_extension_api::{ApiResultExt, ExtensionContext, Hooks};

const FOOD_EXHAUSTION_RULE: &str = "food_rules:food_exhaustion";

fn pre_init(mut hooks: Hooks<'_>) -> Result<(), String> {
    hooks.on_content(|registry| {
        registry
            .register_food_exhaustion_rule(FOOD_EXHAUSTION_RULE.into())
            .into_result()
    })
}

fn init(_context: ExtensionContext<'_>) -> Result<(), String> {
    Ok(())
}

steel_extension_api::export_extension!("food-rules", pre_init, init);
