//! `/hg chests find`: walks a box chunk by chunk over several ticks and collects loot containers.
//!
//! Extensions cannot load chunks, so a chunk that cannot be read waits until its `ChunkLoadEvent`
//! and is then read again from its start. The scan finishes once every chunk of the box was read.
use std::collections::{HashSet, VecDeque};

use steel_extension_api::{BlockPos, text::Text};

/// Blocks that hold a vanilla loot table and that the setup commands handle.
pub const CONTAINER_BLOCKS: [&str; 3] = [
    "minecraft:chest",
    "minecraft:trapped_chest",
    "minecraft:barrel",
];

/// Blocks along one horizontal side of a chunk.
const CHUNK_WIDTH: i32 = 16;

/// Chunk column coordinates `(x, z)`.
pub type ChunkXZ = (i32, i32);

/// The chunk column holding a block X or Z.
pub const fn chunk_coord(block: i32) -> i32 {
    block.div_euclid(CHUNK_WIDTH)
}

/// Every position in an inclusive box, x fastest, then z, then y.
#[derive(Debug, Clone)]
pub struct BoxPositions {
    min: BlockPos,
    max: BlockPos,
    next: Option<BlockPos>,
}

impl BoxPositions {
    /// The box spanned by two corners in any order.
    pub fn new(a: BlockPos, b: BlockPos) -> Self {
        let min = BlockPos {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            z: a.z.min(b.z),
        };
        let max = BlockPos {
            x: a.x.max(b.x),
            y: a.y.max(b.y),
            z: a.z.max(b.z),
        };
        Self {
            min,
            max,
            next: Some(min),
        }
    }

    /// Number of blocks in the box.
    pub fn volume(&self) -> u64 {
        let side = |min: i32, max: i32| max.abs_diff(min) + 1;
        u64::from(side(self.min.x, self.max.x))
            * u64::from(side(self.min.y, self.max.y))
            * u64::from(side(self.min.z, self.max.z))
    }

    /// The part of this box inside chunk column `chunk`.
    fn in_chunk(&self, (chunk_x, chunk_z): ChunkXZ) -> Self {
        let clamp = |chunk: i32, min: i32, max: i32| {
            let start = chunk * CHUNK_WIDTH;
            (min.max(start), max.min(start + CHUNK_WIDTH - 1))
        };
        let (min_x, max_x) = clamp(chunk_x, self.min.x, self.max.x);
        let (min_z, max_z) = clamp(chunk_z, self.min.z, self.max.z);
        Self::new(
            BlockPos {
                x: min_x,
                y: self.min.y,
                z: min_z,
            },
            BlockPos {
                x: max_x,
                y: self.max.y,
                z: max_z,
            },
        )
    }

    /// Chunk columns the box touches, x fastest, then z.
    fn chunks(&self) -> impl Iterator<Item = ChunkXZ> {
        let (min_x, max_x) = (chunk_coord(self.min.x), chunk_coord(self.max.x));
        let (min_z, max_z) = (chunk_coord(self.min.z), chunk_coord(self.max.z));
        (min_z..=max_z).flat_map(move |z| (min_x..=max_x).map(move |x| (x, z)))
    }
}

impl Iterator for BoxPositions {
    type Item = BlockPos;

    fn next(&mut self) -> Option<BlockPos> {
        let current = self.next?;
        let mut next = current;
        self.next = if current.x < self.max.x {
            next.x += 1;
            Some(next)
        } else if current.z < self.max.z {
            next.x = self.min.x;
            next.z += 1;
            Some(next)
        } else if current.y < self.max.y {
            next.x = self.min.x;
            next.z = self.min.z;
            next.y += 1;
            Some(next)
        } else {
            None
        };
        Some(current)
    }
}

/// The chunk being read; its finds count only once the whole chunk was read.
#[derive(Debug, Clone)]
struct ChunkCursor {
    chunk: ChunkXZ,
    positions: BoxPositions,
    found: Vec<(BlockPos, &'static str)>,
}

/// A running scan of one world.
#[derive(Debug, Clone)]
pub struct ChestScan {
    world: String,
    area: BoxPositions,
    queue: VecDeque<ChunkXZ>,
    /// Chunks that could not be read; they return to `queue` when they load.
    waiting: HashSet<ChunkXZ>,
    current: Option<ChunkCursor>,
    total_chunks: usize,
    read_chunks: usize,
    found: Vec<(BlockPos, &'static str)>,
}

impl ChestScan {
    pub fn new(world: String, area: BoxPositions) -> Self {
        let queue: VecDeque<_> = area.chunks().collect();
        Self {
            world,
            total_chunks: queue.len(),
            area,
            queue,
            waiting: HashSet::new(),
            current: None,
            read_chunks: 0,
            found: Vec::new(),
        }
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    /// Reads up to `budget` blocks; `classify(world, pos)` names the container there, if any.
    /// A read error (an unloaded chunk) drops that chunk's partial finds and makes it wait.
    /// Returns whether the scan is done.
    pub fn step(
        &mut self,
        budget: usize,
        mut classify: impl FnMut(&str, BlockPos) -> Result<Option<&'static str>, String>,
    ) -> bool {
        let mut left = budget;
        while left > 0 {
            if self.current.is_none() {
                let Some(chunk) = self.queue.pop_front() else {
                    break;
                };
                self.current = Some(ChunkCursor {
                    chunk,
                    positions: self.area.in_chunk(chunk),
                    found: Vec::new(),
                });
            }
            let Some(cursor) = &mut self.current else {
                break;
            };
            let mut failed = false;
            for pos in cursor.positions.by_ref().take(left) {
                left -= 1;
                match classify(&self.world, pos) {
                    Ok(Some(kind)) => cursor.found.push((pos, kind)),
                    Ok(None) => {}
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                self.waiting.insert(cursor.chunk);
                self.current = None;
            } else if cursor.positions.next.is_none() {
                self.found.append(&mut cursor.found);
                self.read_chunks += 1;
                self.current = None;
            }
        }
        self.is_done()
    }

    /// A chunk of this scan's world loaded; a waiting chunk is read again.
    pub fn chunk_loaded(&mut self, chunk: ChunkXZ) {
        if self.waiting.remove(&chunk) {
            self.queue.push_back(chunk);
        }
    }

    pub fn is_done(&self) -> bool {
        self.queue.is_empty() && self.waiting.is_empty() && self.current.is_none()
    }

    /// Whether only unloaded chunks are left.
    pub fn is_waiting(&self) -> bool {
        self.queue.is_empty() && self.current.is_none() && !self.waiting.is_empty()
    }

    pub fn progress(&self) -> String {
        format!(
            "{}/{} chunks read in {}, {} waiting to be loaded, {} containers found",
            self.read_chunks,
            self.total_chunks,
            self.world,
            self.waiting.len(),
            self.found.len()
        )
    }

    /// One line per container, then the count. Clicking a line teleports the reader on top of
    /// that container in their current world.
    pub fn report(&self) -> Text {
        let mut text = Text::new("");
        for (pos, kind) in &self.found {
            let teleport = format!("/tp {} {} {}", pos.x, pos.y + 1, pos.z);
            text = text.append(
                Text::new(format!("{} {} {}: {kind}\n", pos.x, pos.y, pos.z))
                    .color("aqua")
                    .click_run_command(teleport.clone())
                    .hover(Text::new(teleport)),
            );
        }
        text.append(Text::new(format!(
            "{} containers in {}",
            self.found.len(),
            self.world
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pos(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos { x, y, z }
    }

    fn chests_at(chests: &[BlockPos]) -> impl Fn(BlockPos) -> Option<&'static str> + '_ {
        |p| chests.contains(&p).then_some("minecraft:chest")
    }

    #[test]
    fn box_visits_every_position_once_with_corners_in_any_order() {
        let positions: Vec<_> = BoxPositions::new(pos(1, 5, -1), pos(0, 4, 0)).collect();
        assert_eq!(positions.len(), 8);
        assert_eq!(positions.first(), Some(&pos(0, 4, -1)));
        assert_eq!(positions.last(), Some(&pos(1, 5, 0)));
        let mut unique = positions.clone();
        unique.sort_by_key(|p| (p.x, p.y, p.z));
        unique.dedup();
        assert_eq!(unique.len(), positions.len());
        assert_eq!(BoxPositions::new(pos(1, 5, -1), pos(0, 4, 0)).volume(), 8);
    }

    #[test]
    fn box_across_negative_chunk_borders_reads_each_block_once() {
        let area = BoxPositions::new(pos(-17, 0, -1), pos(16, 1, 15));
        let mut scan = ChestScan::new("w".into(), area.clone());
        assert_eq!(scan.total_chunks, 8);
        let mut reads = Vec::new();
        let mut ticks = 0;
        while !scan.step(7, |_, p| {
            reads.push(p);
            Ok(None)
        }) {
            ticks += 1;
        }
        assert!(ticks > 0, "the budget splits the scan across ticks");
        let volume = usize::try_from(area.volume()).unwrap_or(usize::MAX);
        assert_eq!(reads.len(), volume);
        reads.sort_by_key(|p| (p.x, p.y, p.z));
        reads.dedup();
        assert_eq!(reads.len(), volume);
    }

    #[test]
    fn unloaded_chunk_waits_and_is_read_after_it_loads() {
        let chests = [pos(1, 0, 0), pos(17, 0, 0)];
        let is_chest = chests_at(&chests);
        let mut loaded = HashSet::from([(0, 0)]);
        let mut scan = ChestScan::new("w".into(), BoxPositions::new(pos(0, 0, 0), pos(31, 0, 0)));
        let read = |scan: &mut ChestScan, loaded: &HashSet<ChunkXZ>| {
            scan.step(usize::MAX, |_, p| {
                if loaded.contains(&(chunk_coord(p.x), chunk_coord(p.z))) {
                    Ok(is_chest(p))
                } else {
                    Err("block's chunk is not loaded".into())
                }
            })
        };

        assert!(!read(&mut scan, &loaded));
        assert!(scan.is_waiting());
        assert_eq!(
            scan.progress(),
            "1/2 chunks read in w, 1 waiting to be loaded, 1 containers found"
        );

        loaded.insert((1, 0));
        scan.chunk_loaded((1, 0));
        assert!(read(&mut scan, &loaded));
        assert_eq!(
            scan.report().plain(),
            "1 0 0: minecraft:chest\n17 0 0: minecraft:chest\n2 containers in w"
        );
    }

    #[test]
    fn chunk_unloading_mid_read_is_read_again_without_duplicates() {
        let chests = [pos(0, 0, 0)];
        let is_chest = chests_at(&chests);
        let mut scan = ChestScan::new("w".into(), BoxPositions::new(pos(0, 0, 0), pos(3, 0, 0)));
        // First tick reads the chest, second tick finds the chunk unloaded.
        assert!(!scan.step(2, |_, p| Ok(is_chest(p))));
        assert!(!scan.step(2, |_, _| Err("block's chunk is not loaded".into())));
        assert!(scan.is_waiting());

        scan.chunk_loaded((0, 0));
        assert!(scan.step(usize::MAX, |_, p| Ok(is_chest(p))));
        assert_eq!(
            scan.report().plain(),
            "0 0 0: minecraft:chest\n1 containers in w"
        );
    }
}
