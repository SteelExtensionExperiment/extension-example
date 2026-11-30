use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    path::Path,
    sync::{Arc, Weak},
};

use rayon::ThreadPoolBuilder;
use serde::Deserialize;
use steel_core::{
    block_entity::init_block_entities,
    chunk::status::ChunkStatus,
    chunk_saver::{
        PersistentBiomeData, PersistentBlockEntity, PersistentBlockState, PersistentChunk,
        PersistentSection, PreparedChunkSave, RamOnlyStorage, RegionManager,
    },
    level_data::{LevelData, WorldGenerationSettings},
    world::template::WorldTemplate,
    worldgen::generator::registry::WorldGeneratorRegistry,
};
use steel_registry::{
    REGISTRY, RegistryExt, init_vanilla_registry, vanilla_biomes, vanilla_blocks,
    vanilla_dimension_types,
};
use steel_utils::{BlockPos, ChunkPos, Identifier};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIDE: usize = 16;
const SECTION_VOLUME: usize = SIDE * SIDE * SIDE;

#[derive(Deserialize)]
struct SourceState {
    name: Identifier,
    properties: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Source {
    palette: Vec<SourceState>,
    blocks: Vec<[i32; 4]>,
    #[serde(default)]
    block_entities: Vec<SourceBlockEntity>,
    spawn: Option<[i32; 3]>,
}

#[derive(Deserialize)]
struct SourceBlockEntity {
    pos: [i32; 3],
    #[serde(rename = "type")]
    kind: Identifier,
    nbt: Vec<u8>,
}

fn resolve(source: &SourceState) -> Result<(PersistentBlockState<'static>, bool)> {
    let block = REGISTRY
        .blocks
        .by_key(&source.name)
        .ok_or_else(|| format!("unknown block {}", source.name))?;
    let overrides = source
        .properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()));
    let state = REGISTRY
        .blocks
        .state_id_from_block_defaulted_properties(block, overrides)
        .ok_or_else(|| format!("invalid properties for {}", source.name))?;
    Ok((
        PersistentBlockState {
            name: block.key.clone(),
            properties: REGISTRY.blocks.properties(state).collect(),
        },
        REGISTRY.block_entity_types.has_block_entity(block),
    ))
}

fn section(cells: &[u16; SECTION_VOLUME]) -> PersistentSection {
    let mut palette = cells.to_vec();
    palette.sort_unstable();
    palette.dedup();
    let biomes = PersistentBiomeData::Homogeneous { biome: 0 };
    if palette.len() == 1 {
        return PersistentSection::Homogeneous {
            block_state: palette[0],
            biomes,
        };
    }
    let width = (usize::BITS - (palette.len() - 1).leading_zeros()).next_power_of_two() as usize;
    let per_word = u64::BITS as usize / width;
    let mut words = vec![0; SECTION_VOLUME.div_ceil(per_word)];
    for (i, state) in cells.iter().enumerate() {
        let local = palette.partition_point(|entry| entry < state);
        words[i / per_word] |= (local as u64) << ((i % per_word) * width);
    }
    PersistentSection::Heterogeneous {
        palette,
        bits_per_entry: width as u8,
        block_data: words.into(),
        biomes,
    }
}

struct ChunkBlocks {
    sections: BTreeMap<usize, Box<[u16; SECTION_VOLUME]>>,
    block_entities: Vec<PersistentBlockEntity>,
}

impl ChunkBlocks {
    fn new() -> Self {
        Self {
            sections: BTreeMap::new(),
            block_entities: Vec::new(),
        }
    }

    fn prepare(
        self,
        pos: ChunkPos,
        height: usize,
        palette: &[PersistentBlockState<'static>],
    ) -> PreparedChunkSave {
        let sections = (0..height / SIDE)
            .map(|section_index| {
                self.sections.get(&section_index).map_or_else(
                    || PersistentSection::Homogeneous {
                        block_state: 0,
                        biomes: PersistentBiomeData::Homogeneous { biome: 0 },
                    },
                    |cells| section(cells),
                )
            })
            .collect();
        PreparedChunkSave {
            pos,
            // Steel builds light and heightmaps when this chunk is promoted to Full.
            status: ChunkStatus::Features,
            persistent: PersistentChunk {
                last_modified: 0,
                inhabited_time: 0,
                block_states: palette.to_vec(),
                biomes: vec![vanilla_biomes::THE_VOID.key.clone()],
                sections,
                block_entities: self.block_entities,
                entities: vec![],
                block_ticks: vec![],
                fluid_ticks: vec![],
                heightmaps: vec![],
                light: Default::default(),
                postprocessing: vec![vec![]; height / SIDE],
                structure_starts: vec![],
                structure_references: vec![],
                pois: vec![],
                block_attachments: vec![],
            },
            handled_runtime_entity_ids: vec![],
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: shorten-template <extracted.json> <new output directory>".into());
    }
    let source: Source = serde_json::from_slice(&fs::read(&args[1])?)?;
    let out = Path::new(&args[2]);
    init_vanilla_registry();
    init_block_entities();
    let generators = WorldGeneratorRegistry::new_with_builtins()?;
    let generator = Identifier::from_steel("empty");
    let config: toml::Value = toml::from_str("dimension_type = 'minecraft:overworld'")?;
    let dim = generators
        .validate_config(&generator, &config)?
        .dimension_type();
    let mut data = LevelData::new_with_seed(0);
    let [x, y, z] = source.spawn.unwrap_or([0, 106, 0]);
    data.spawn.x = x;
    data.spawn.y = y;
    data.spawn.z = z;
    data.initialized = source.spawn.is_some();
    data.generation = Some(WorldGenerationSettings::from_generator_config(
        generator,
        &config,
        vanilla_dimension_types::OVERWORLD.key.clone(),
        dim.min_y,
        dim.height,
    ));
    let (palette, needs_entity): (Vec<_>, Vec<_>) = source
        .palette
        .iter()
        .map(resolve)
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    if palette.first().map(|s| &s.name) != Some(&vanilla_blocks::AIR.key) {
        return Err("source palette must start with air".into());
    }
    let mut entities = BTreeMap::new();
    for entity in source.block_entities {
        if entities.insert(entity.pos, entity).is_some() {
            return Err("duplicate block entity position".into());
        }
    }
    let mut chunks = BTreeMap::new();
    for [x, y, z, raw_state] in source.blocks.iter().copied() {
        let state = u16::try_from(raw_state)?;
        let &has_block_entity = needs_entity
            .get(usize::from(state))
            .ok_or("state outside palette")?;
        if !(dim.min_y..dim.min_y + dim.height).contains(&y) {
            return Err(format!("block at {x},{y},{z} outside the dimension").into());
        }
        let chunk = chunks
            .entry((x.div_euclid(16), z.div_euclid(16)))
            .or_insert_with(ChunkBlocks::new);
        let section = (y - dim.min_y) as usize / SIDE;
        let cells = chunk
            .sections
            .entry(section)
            .or_insert_with(|| Box::new([0; SECTION_VOLUME]));
        let index = ((y.rem_euclid(16) * 16 + z.rem_euclid(16)) * 16 + x.rem_euclid(16)) as usize;
        cells[index] = state;
        if has_block_entity {
            let (entity_type, nbt_data) = match entities.remove(&[x, y, z]) {
                Some(entity) => (Some(entity.kind), entity.nbt),
                None => (None, Vec::new()),
            };
            chunk.block_entities.push(PersistentBlockEntity {
                x: x.rem_euclid(16) as u8,
                y: y.try_into()?,
                z: z.rem_euclid(16) as u8,
                entity_type,
                nbt_data,
            });
        }
    }
    if !entities.is_empty() {
        return Err("block entity is not attached to a valid source block".into());
    }
    let pool = ThreadPoolBuilder::new().num_threads(1).build()?;
    fs::create_dir(out)?;
    fs::create_dir(out.join("region"))?;
    let region = RegionManager::new(out.join("region"));
    let count = chunks.len();
    for ((x, z), chunk) in chunks {
        region
            .save_chunk_data(
                chunk.prepare(ChunkPos::new(x, z), dim.height as usize, &palette),
                &pool,
            )
            .await?;
    }
    region.close_all().await?;
    fs::write(out.join("level.toml"), toml::to_string_pretty(&data)?)?;
    let template = Arc::new(
        WorldTemplate::load(Identifier::from_steel("shorten"), out, &generators, &pool).await?,
    );
    if template.chunk_count() != count || count == 0 {
        return Err("template readback lost chunks".into());
    }
    let edited = RamOnlyStorage::from_template(Arc::clone(&template));
    let fresh = RamOnlyStorage::from_template(Arc::clone(&template));
    let mut verified = BTreeMap::new();
    for [x, y, z, state] in source.blocks.iter().copied() {
        let coords = (x.div_euclid(16), z.div_euclid(16));
        if let std::collections::btree_map::Entry::Vacant(slot) = verified.entry(coords) {
            let loaded = fresh
                .load_chunk(
                    ChunkPos::new(coords.0, coords.1),
                    dim.min_y,
                    dim.height,
                    Weak::new(),
                    &pool,
                )
                .await?
                .ok_or("source chunk missing from clone")?;
            slot.insert(loaded.chunk);
        }
        let pos = BlockPos::new(x, y, z);
        let id = verified[&coords].get_block_state(pos);
        let expected = &palette[state as usize];
        if REGISTRY.blocks.by_state_id(id).map(|b| &b.key) != Some(&expected.name)
            || REGISTRY
                .blocks
                .properties(id)
                .ne(expected.properties.iter().copied())
        {
            return Err(format!("clone block at {pos:?} differs from source").into());
        }
    }
    if source.spawn.is_some() {
        println!(
            "Verified {} lobby blocks in {count} saved chunks",
            source.blocks.len()
        );
        return Ok(());
    }
    let blue_pos = BlockPos::new(100, 100, 0);
    let blue_chunk = ChunkPos::new(6, 0);
    edited
        .save_chunk_data(ChunkBlocks::new().prepare(blue_chunk, dim.height as usize, &palette))
        .await?;
    for (storage, pos, chunk_pos, expected) in [
        (&edited, blue_pos, blue_chunk, &vanilla_blocks::AIR),
        (&fresh, blue_pos, blue_chunk, &vanilla_blocks::BLUE_BED),
        (
            &fresh,
            BlockPos::new(-100, 100, 0),
            ChunkPos::new(-7, 0),
            &vanilla_blocks::RED_BED,
        ),
    ] {
        let loaded = storage
            .load_chunk(chunk_pos, dim.min_y, dim.height, Weak::new(), &pool)
            .await?
            .ok_or("bed chunk missing")?;
        let state = loaded.chunk.get_block_state(pos);
        if REGISTRY.blocks.by_state_id(state).map(|b| &b.key) != Some(&expected.key) {
            return Err(format!("unexpected block at {pos:?}").into());
        }
    }
    println!(
        "Verified {} source blocks, {count} saved chunks, two team beds and independent RAM clones",
        source.blocks.len()
    );
    Ok(())
}
