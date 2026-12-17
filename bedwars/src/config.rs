use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub type Marker = [i32; 3];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub arenas: Vec<Arena>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arena {
    pub modes: BTreeMap<String, usize>,
    pub name: String,
    pub spectator: Marker,
    pub build_min: Marker,
    pub build_max: Marker,
    pub teams: Vec<Base>,
    pub diamonds: Vec<Marker>,
    pub emeralds: Vec<Marker>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    pub color: String,
    pub spawn: Marker,
    pub bed: [Marker; 2],
    pub chest: Marker,
    pub shop: Marker,
    pub upgrades: Marker,
    pub forge: Marker,
}

impl Settings {
    pub fn parse(input: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(input).map_err(|error| error.to_string())?;
        if config.arenas.is_empty() {
            return Err("No Bed Wars arenas are configured.".into());
        }

        let mut keys = BTreeSet::new();
        for arena in &config.arenas {
            if !keys.insert(&arena.name) {
                return Err(format!("Duplicate arena name {}", arena.name));
            }
            arena
                .validate()
                .map_err(|e| format!("{}: {e}", arena.name))?;
        }
        Ok(config)
    }
}

impl Arena {
    /// One block in each chunk containing a gameplay marker.
    pub fn required_chunks(&self) -> Vec<steel_extension_api::BlockPos> {
        let markers = self
            .teams
            .iter()
            .flat_map(|base| {
                [
                    base.spawn,
                    base.bed[0],
                    base.bed[1],
                    base.chest,
                    base.forge,
                    base.shop,
                    base.upgrades,
                ]
            })
            .chain(self.diamonds.iter().chain(&self.emeralds).copied())
            .chain([self.spectator]);
        let mut chunks = BTreeSet::new();
        markers
            .filter(|[x, _, z]| chunks.insert((x.div_euclid(16), z.div_euclid(16))))
            .map(crate::session::block)
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if self.modes.is_empty()
            || self.name.is_empty()
            || self
                .modes
                .iter()
                .any(|(game, size)| game.is_empty() || !(1..=4).contains(size))
            || self.teams.len() < 2
        {
            return Err("Each arena needs a name, at least two teams, and at least one named queue with a team size of 1–4.".into());
        }
        if (0..3).any(|axis| self.build_min[axis] >= self.build_max[axis]) {
            return Err("Invalid build limits".into());
        }
        if self.diamonds.is_empty() || self.emeralds.is_empty() {
            return Err(
                "Each arena needs at least one diamond generator and one emerald generator.".into(),
            );
        }

        let mut colors = BTreeSet::new();
        let mut markers = BTreeSet::from([self.spectator]);
        for base in &self.teams {
            if base.color.is_empty() || !colors.insert(&base.color) {
                return Err(format!("Invalid or duplicate team color {:?}", base.color));
            }
            let [a, b] = base.bed;
            if a[1] != b[1] || u64::from(a[0].abs_diff(b[0])) + u64::from(a[2].abs_diff(b[2])) != 1
            {
                return Err(format!(
                    "The two halves of the {} bed must be next to each other on the same level.",
                    base.color
                ));
            }
            for marker in [
                base.spawn,
                base.shop,
                base.upgrades,
                base.forge,
                base.chest,
                a,
                b,
            ] {
                if !markers.insert(marker) {
                    return Err(format!("Duplicate marker at {marker:?}"));
                }
            }
        }
        for marker in self.diamonds.iter().chain(&self.emeralds) {
            if !markers.insert(*marker) {
                return Err(format!("Duplicate generator at {marker:?}"));
            }
        }
        if let Some(outside) = markers.iter().find(|pos| {
            (0..3).any(|axis| !(self.build_min[axis]..=self.build_max[axis]).contains(&pos[axis]))
        }) {
            return Err(format!(
                "Marker at {outside:?} is outside the build limits."
            ));
        }
        Ok(())
    }
}

impl Base {
    pub fn check_layout(&self, world: &steel_extension_api::World<'_>) -> Result<(), String> {
        use crate::{api, session::block};
        use steel_extension_api::{block_key, parse_block_state};

        let chest = api(world.block(block(self.chest)))?;
        if block_key(chest).as_str() != "minecraft:chest"
            || !chest
                .property("type".into())
                .as_ref()
                .is_some_and(|kind| kind.as_str() == "single")
        {
            return Err(format!("Expected a single team chest at {:?}.", self.chest));
        }

        let [a, b] = self.bed;
        let (forward, back) = match (b[0].cmp(&a[0]), b[2].cmp(&a[2])) {
            (std::cmp::Ordering::Greater, _) => ("east", "west"),
            (std::cmp::Ordering::Less, _) => ("west", "east"),
            (_, std::cmp::Ordering::Greater) => ("south", "north"),
            _ => ("north", "south"),
        };
        let observed = [api(world.block(block(a)))?, api(world.block(block(b)))?];
        let state = |part, facing| {
            let text = format!("minecraft:{}_bed[part={part},facing={facing}]", self.color);
            api(parse_block_state(text.as_str().into()))
        };
        if observed == [state("foot", forward)?, state("head", forward)?]
            || observed == [state("head", back)?, state("foot", back)?]
        {
            return Ok(());
        }
        Err(format!(
            "Expected both halves of a {} bed at {a:?} and {b:?}.",
            self.color
        ))
    }
}
