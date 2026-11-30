//! Team glass uses normal explosion resistance while rays traverse the arena.

use std::collections::BTreeSet;

use steel_extension_api::content::{
    BlockDefinition, BlockItemDefinition, BlockProperties, ContentRegistry, ItemAppearance,
    ItemDefinition,
};

use crate::{api, config::Settings};

const BLAST_RESISTANCE: f32 = 300.0;

pub(crate) fn key(color: &str) -> String {
    format!("bedwars:{color}_glass")
}

pub(crate) fn register(registry: &mut ContentRegistry<'_>) -> Result<(), String> {
    let settings = Settings::parse(registry.config().as_str())?;
    let colors: BTreeSet<_> = settings
        .arenas
        .iter()
        .flat_map(|arena| arena.teams.iter().map(|base| base.color.as_str()))
        .collect();
    for color in colors {
        let key = key(color);
        let vanilla = format!("minecraft:{color}_stained_glass");
        let mut properties = BlockProperties::of_full_copy(&vanilla);
        properties.explosion_resistance = Some(BLAST_RESISTANCE).into();
        let appearance = ItemAppearance::new(&vanilla);
        api(registry.register_block_item(BlockItemDefinition {
            block: BlockDefinition::new(&key)
                .properties(properties)
                .vanilla_geometry(vanilla.as_str().into()),
            item: ItemDefinition {
                key: key.as_str().into(),
                name: "Explosionsfestes Glas".into(),
                appearance,
                max_stack_size: 64,
            },
            drop_self: false,
        }))?;
    }
    Ok(())
}
