//! `/hg chests find|setall`: walks a box chunk by chunk over several ticks and collects loot
//! containers with their assigned table.
//!
//! Extensions cannot load chunks, so a chunk that cannot be read waits until its `ChunkLoadEvent`
//! and is then read again from its start. The scan finishes once every chunk of the box was read.
//! `setall` empties each container and assigns its table right after each chunk is read, while
//! that chunk is still loaded.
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

/// A loot container a scan found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// Block key, one of [`CONTAINER_BLOCKS`].
    pub kind: &'static str,
    /// Pending loot table key, if one is assigned.
    pub table: Option<String>,
}

/// What a scan does with the containers it finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanMode {
    /// List them.
    Find,
    /// Assign `table` to them; with `only_unassigned`, only to those without a table.
    Assign {
        table: String,
        only_unassigned: bool,
    },
}

/// The chunk being read; its finds count only once the whole chunk was read.
#[derive(Debug, Clone)]
struct ChunkCursor {
    chunk: ChunkXZ,
    positions: BoxPositions,
    found: Vec<(BlockPos, Container)>,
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
    found: Vec<(BlockPos, Container)>,
    mode: ScanMode,
    /// Finds before this index went through [`Self::assign_new`].
    assigned_up_to: usize,
    /// `Assign` only: containers that kept their table and the ones the host refused.
    skipped: usize,
    failed: Vec<(BlockPos, String)>,
}

impl ChestScan {
    pub fn new(world: String, area: BoxPositions, mode: ScanMode) -> Self {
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
            mode,
            assigned_up_to: 0,
            skipped: 0,
            failed: Vec::new(),
        }
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    /// Reads up to `budget` blocks; `classify(world, pos)` describes the container there, if any.
    /// A read error (an unloaded chunk) drops that chunk's partial finds and makes it wait.
    /// Returns whether the scan is done.
    pub fn step(
        &mut self,
        budget: usize,
        mut classify: impl FnMut(&str, BlockPos) -> Result<Option<Container>, String>,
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
                    Ok(Some(container)) => cursor.found.push((pos, container)),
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

    /// In `Assign` mode, calls `set(pos, table)` for every container found since the last call,
    /// skipping assigned ones when only unassigned ones are wanted. Call after every
    /// [`Self::step`], so each set runs in the tick its chunk was read and is still loaded.
    pub fn assign_new(&mut self, mut set: impl FnMut(BlockPos, &str) -> Result<(), String>) {
        let ScanMode::Assign {
            table,
            only_unassigned,
        } = &self.mode
        else {
            return;
        };
        for (pos, container) in &mut self.found[self.assigned_up_to..] {
            if *only_unassigned && container.table.is_some() {
                self.skipped += 1;
                continue;
            }
            match set(*pos, table) {
                Ok(()) => container.table = Some(table.clone()),
                Err(error) => self.failed.push((*pos, error)),
            }
        }
        self.assigned_up_to = self.found.len();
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

    /// `Find`: one line per container with its table, then the counts. Clicking a line teleports
    /// the reader on top of that container in their current world.
    /// `Assign`: the counts, then one line per container the host refused.
    pub fn report(&self) -> Text {
        let mut text = Text::new("");
        if let ScanMode::Assign { table, .. } = &self.mode {
            for (pos, error) in &self.failed {
                text = text.append(teleport_line(*pos, &format!("not set: {error}")).color("red"));
            }
            let set = self.found.len() - self.skipped - self.failed.len();
            return text.append(Text::new(format!(
                "set {table} on {set} of {} containers in {}, {} kept their table, {} failed",
                self.found.len(),
                self.world,
                self.skipped,
                self.failed.len()
            )));
        }
        for (pos, container) in &self.found {
            let table = container.table.as_deref().unwrap_or("no table");
            text = text.append(
                teleport_line(*pos, &format!("{} -> {table}", container.kind)).color("aqua"),
            );
        }
        let assigned = self
            .found
            .iter()
            .filter(|(_, container)| container.table.is_some())
            .count();
        text.append(Text::new(format!(
            "{} containers in {}: {assigned} with a table, {} without",
            self.found.len(),
            self.world,
            self.found.len() - assigned
        )))
    }
}

/// `x y z: detail`, teleporting the reader on top of `pos` when clicked.
fn teleport_line(pos: BlockPos, detail: &str) -> Text {
    let teleport = format!("/tp {} {} {}", pos.x, pos.y + 1, pos.z);
    Text::new(format!("{} {} {}: {detail}\n", pos.x, pos.y, pos.z))
        .click_run_command(teleport.clone())
        .hover(Text::new(teleport))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const fn pos(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos { x, y, z }
    }

    fn chest(table: Option<&str>) -> Container {
        Container {
            kind: "minecraft:chest",
            table: table.map(str::to_owned),
        }
    }

    fn chests_at(chests: &[BlockPos]) -> impl Fn(BlockPos) -> Option<Container> + '_ {
        |p| chests.contains(&p).then(|| chest(None))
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
        let mut scan = ChestScan::new("w".into(), area.clone(), ScanMode::Find);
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
        let mut scan = ChestScan::new(
            "w".into(),
            BoxPositions::new(pos(0, 0, 0), pos(31, 0, 0)),
            ScanMode::Find,
        );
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
            "1 0 0: minecraft:chest -> no table\n17 0 0: minecraft:chest -> no table\n2 containers in w: 0 with a table, 2 without"
        );
    }

    #[test]
    fn chunk_unloading_mid_read_is_read_again_without_duplicates() {
        let chests = [pos(0, 0, 0)];
        let is_chest = chests_at(&chests);
        let mut scan = ChestScan::new(
            "w".into(),
            BoxPositions::new(pos(0, 0, 0), pos(3, 0, 0)),
            ScanMode::Find,
        );
        // First tick reads the chest, second tick finds the chunk unloaded.
        assert!(!scan.step(2, |_, p| Ok(is_chest(p))));
        assert!(!scan.step(2, |_, _| Err("block's chunk is not loaded".into())));
        assert!(scan.is_waiting());

        scan.chunk_loaded((0, 0));
        assert!(scan.step(usize::MAX, |_, p| Ok(is_chest(p))));
        assert_eq!(
            scan.report().plain(),
            "0 0 0: minecraft:chest -> no table\n1 containers in w: 0 with a table, 1 without"
        );
    }

    #[test]
    fn setall_assigns_each_chunk_once_read_and_keeps_existing_tables_when_asked() {
        // (0,0,0) has a table, (1,0,0) has none, (17,0,0) is refused by the host.
        let containers = |p: BlockPos| match p.x {
            0 => Some(chest(Some("hungergames:center"))),
            1 | 17 => Some(chest(None)),
            _ => None,
        };
        let mode = ScanMode::Assign {
            table: "hungergames:random".into(),
            only_unassigned: true,
        };
        let mut scan = ChestScan::new(
            "w".into(),
            BoxPositions::new(pos(0, 0, 0), pos(31, 0, 0)),
            mode,
        );
        let sets = RefCell::new(Vec::new());
        let set = |p: BlockPos, table: &str| {
            sets.borrow_mut().push((p, table.to_owned()));
            if p.x == 17 {
                Err("refused".to_owned())
            } else {
                Ok(())
            }
        };

        // One chunk per tick: the first chunk is assigned before the second is read.
        assert!(!scan.step(16, |_, p| Ok(containers(p))));
        scan.assign_new(set);
        assert_eq!(
            *sets.borrow(),
            [(pos(1, 0, 0), "hungergames:random".to_owned())]
        );
        assert!(scan.step(16, |_, p| Ok(containers(p))));
        scan.assign_new(set);
        scan.assign_new(set);
        assert_eq!(
            sets.borrow().len(),
            2,
            "every container is set at most once"
        );
        assert_eq!(
            scan.report().plain(),
            "17 0 0: not set: refused\nset hungergames:random on 1 of 3 containers in w, 1 kept their table, 1 failed"
        );
    }
}
