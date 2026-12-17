//! Persisted state: game types, signs, kit choices and the open/closed switch.
//!
//! Each file is TOML in the extension data directory, written atomically. A file that cannot be
//! read or fails validation refuses to start the extension, naming the file and the cause.

use std::{
    collections::{BTreeSet, HashMap},
    fmt,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use steel_extension_api::{inventory_snapshot::InventorySnapshot, players::Uuid};

use crate::{
    access::TICKS_PER_SECOND,
    kits::Kit,
    queues::Size,
    signs::{Catalog, Sign, SignKind, SignPos, Signs},
};

/// Smallest player count of a game type.
pub(crate) const MIN_PLAYERS: u32 = 2;
/// Fill wait of a game type whose file entry names none.
pub(crate) const DEFAULT_FILL_WAIT_SECONDS: u32 = 20;
/// Shortest fill wait.
pub(crate) const MIN_FILL_WAIT_SECONDS: u32 = 1;

const GAME_TYPES_FILE: &str = "gametypes.toml";
const SIGNS_FILE: &str = "signs.toml";
const CHOICES_FILE: &str = "choices.toml";
const STATE_FILE: &str = "state.toml";
const HEX_DIGITS_PER_BYTE: usize = 2;
const HEX_RADIX: u32 = 16;
const SIGN_KIND_QUEUE: &str = "queue";
const SIGN_KIND_KIT: &str = "kit";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StoreError {
    file: &'static str,
    cause: String,
}

impl StoreError {
    fn new(file: &'static str, cause: impl fmt::Display) -> Self {
        Self {
            file,
            cause: cause.to_string(),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.cause)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GameType {
    pub name: String,
    /// Most players per match; the exact count when `min_players` equals it.
    pub players: u32,
    /// Fewest players per match, `MIN_PLAYERS..=players`.
    pub min_players: u32,
    /// Seconds a queue at `min_players` waits for more players. Unused in exact mode.
    pub fill_wait_seconds: u32,
    pub enabled: bool,
    pub kits: Vec<Kit>,
}

impl GameType {
    /// Exact mode: every match has `players` players and there is no fill wait.
    pub(crate) fn is_exact(&self) -> bool {
        self.min_players == self.players
    }

    pub(crate) fn wait_ticks(&self) -> u64 {
        u64::from(self.fill_wait_seconds) * TICKS_PER_SECOND
    }

    /// `None` only when a count does not fit `usize`.
    pub(crate) fn size(&self) -> Option<Size> {
        Some(Size {
            min: usize::try_from(self.min_players).ok()?,
            max: usize::try_from(self.players).ok()?,
            wait_ticks: self.wait_ticks(),
        })
    }

    /// `24`, or `4-24` when the game type has a minimum below its maximum.
    pub(crate) fn players_text(&self) -> String {
        if self.is_exact() {
            self.players.to_string()
        } else {
            format!("{}-{}", self.min_players, self.players)
        }
    }
}

/// The kit each player chose per game type.
pub(crate) type Choices = HashMap<(Uuid, String), String>;

#[derive(Debug)]
pub(crate) struct Store {
    dir: PathBuf,
    pub game_types: Vec<GameType>,
    pub signs: Signs,
    pub choices: Choices,
    pub open: bool,
}

impl Catalog for Store {
    fn kits(&self, game_type: &str) -> Option<&[Kit]> {
        self.game_type(game_type).map(|found| found.kits.as_slice())
    }
}

#[derive(Serialize, Deserialize, Default)]
struct GameTypesFile {
    #[serde(default)]
    game_types: Vec<GameTypeEntry>,
}

#[derive(Serialize, Deserialize)]
struct GameTypeEntry {
    name: String,
    players: u32,
    /// Absent: exact mode, the same as `players`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min_players: Option<u32>,
    /// Absent: [`DEFAULT_FILL_WAIT_SECONDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fill_wait_seconds: Option<u32>,
    enabled: bool,
    #[serde(default)]
    kits: Vec<KitEntry>,
}

#[derive(Serialize, Deserialize)]
struct KitEntry {
    name: String,
    /// `InventorySnapshot::format`.
    format: u32,
    /// `InventorySnapshot::data` as lowercase hex; the bytes are opaque to this extension.
    data: String,
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(HEX_DIGITS_PER_BYTE) {
        return None;
    }
    (0..text.len())
        .step_by(HEX_DIGITS_PER_BYTE)
        .map(|start| u8::from_str_radix(&text[start..start + HEX_DIGITS_PER_BYTE], HEX_RADIX).ok())
        .collect()
}

#[derive(Serialize, Deserialize, Default)]
struct SignsFile {
    #[serde(default)]
    next_id: u32,
    #[serde(default)]
    signs: Vec<SignEntry>,
}

#[derive(Serialize, Deserialize)]
struct SignEntry {
    id: String,
    world: String,
    x: i32,
    y: i32,
    z: i32,
    kind: String,
    game_type: String,
    #[serde(default)]
    kit: String,
}

#[derive(Serialize, Deserialize, Default)]
struct ChoicesFile {
    #[serde(default)]
    choices: Vec<ChoiceEntry>,
}

#[derive(Serialize, Deserialize)]
struct ChoiceEntry {
    uuid: String,
    game_type: String,
    kit: String,
}

#[derive(Serialize, Deserialize, Default)]
struct StateFile {
    #[serde(default)]
    open: bool,
}

fn read<T: DeserializeOwned + Default>(dir: &Path, file: &'static str) -> Result<T, StoreError> {
    let path = dir.join(file);
    if !path.exists() {
        return Ok(T::default());
    }
    let text = fs::read_to_string(&path).map_err(|error| StoreError::new(file, error))?;
    toml::from_str(&text).map_err(|error| StoreError::new(file, error))
}

/// Atomically replaces the file: write a temporary file, then rename.
fn write<T: Serialize>(dir: &Path, file: &'static str, value: &T) -> Result<(), StoreError> {
    let text = toml::to_string(value).map_err(|error| StoreError::new(file, error))?;
    let path = dir.join(file);
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, text)
        .and_then(|()| fs::rename(&temporary, &path))
        .map_err(|error| StoreError::new(file, error))
}

fn game_types_from(file: GameTypesFile) -> Result<Vec<GameType>, StoreError> {
    let mut names = BTreeSet::new();
    let mut game_types = Vec::new();
    for entry in file.game_types {
        if !names.insert(entry.name.clone()) {
            return Err(StoreError::new(
                GAME_TYPES_FILE,
                format!("duplicate game type {}", entry.name),
            ));
        }
        if entry.players < MIN_PLAYERS {
            let cause = format!(
                "game type {} needs at least {MIN_PLAYERS} players",
                entry.name
            );
            return Err(StoreError::new(GAME_TYPES_FILE, cause));
        }
        let min_players = entry.min_players.unwrap_or(entry.players);
        if !(MIN_PLAYERS..=entry.players).contains(&min_players) {
            let cause = format!(
                "game type {} needs min_players between {MIN_PLAYERS} and {}",
                entry.name, entry.players
            );
            return Err(StoreError::new(GAME_TYPES_FILE, cause));
        }
        let fill_wait_seconds = entry.fill_wait_seconds.unwrap_or(DEFAULT_FILL_WAIT_SECONDS);
        if fill_wait_seconds < MIN_FILL_WAIT_SECONDS {
            let cause = format!(
                "game type {} needs fill_wait_seconds of at least {MIN_FILL_WAIT_SECONDS}",
                entry.name
            );
            return Err(StoreError::new(GAME_TYPES_FILE, cause));
        }
        let mut kit_names = BTreeSet::new();
        let mut kits = Vec::new();
        for kit in entry.kits {
            if !kit_names.insert(kit.name.clone()) {
                let cause = format!("duplicate kit {}/{}", entry.name, kit.name);
                return Err(StoreError::new(GAME_TYPES_FILE, cause));
            }
            let Some(data) = hex_decode(&kit.data) else {
                let cause = format!("kit {}/{} has invalid data", entry.name, kit.name);
                return Err(StoreError::new(GAME_TYPES_FILE, cause));
            };
            let snapshot = InventorySnapshot {
                format: kit.format,
                data: data.into_iter().collect(),
            };
            kits.push(Kit {
                name: kit.name,
                snapshot,
            });
        }
        game_types.push(GameType {
            name: entry.name,
            players: entry.players,
            min_players,
            fill_wait_seconds,
            enabled: entry.enabled,
            kits,
        });
    }
    Ok(game_types)
}

fn signs_from(file: SignsFile) -> Result<Signs, StoreError> {
    let mut ids = BTreeSet::new();
    let mut positions = Vec::new();
    let mut signs = Vec::new();
    for entry in file.signs {
        let pos = SignPos {
            world: entry.world,
            x: entry.x,
            y: entry.y,
            z: entry.z,
        };
        if !ids.insert(entry.id.clone()) || positions.contains(&pos) {
            return Err(StoreError::new(
                SIGNS_FILE,
                format!("duplicate sign {}", entry.id),
            ));
        }
        let kind = match (entry.kind.as_str(), entry.kit) {
            (SIGN_KIND_QUEUE, _) => SignKind::Queue {
                game_type: entry.game_type,
            },
            (SIGN_KIND_KIT, kit) if !kit.is_empty() => SignKind::Kit {
                game_type: entry.game_type,
                kit,
            },
            (SIGN_KIND_KIT, _) => {
                return Err(StoreError::new(
                    SIGNS_FILE,
                    format!("kit sign {} has no kit", entry.id),
                ));
            }
            (other, _) => {
                return Err(StoreError::new(
                    SIGNS_FILE,
                    format!("sign {} has unknown kind {other}", entry.id),
                ));
            }
        };
        positions.push(pos.clone());
        signs.push(Sign {
            id: entry.id,
            pos,
            kind,
        });
    }
    Ok(Signs::from_parts(signs, file.next_id))
}

fn choices_from(file: ChoicesFile) -> Result<Choices, StoreError> {
    file.choices
        .into_iter()
        .map(|entry| {
            let uuid = Uuid::parse(&entry.uuid).ok_or_else(|| {
                StoreError::new(CHOICES_FILE, format!("invalid uuid {}", entry.uuid))
            })?;
            Ok(((uuid, entry.game_type), entry.kit))
        })
        .collect()
}

impl Store {
    /// Loads every file; a missing file starts empty.
    pub(crate) fn load(dir: PathBuf) -> Result<Self, StoreError> {
        Ok(Self {
            game_types: game_types_from(read(&dir, GAME_TYPES_FILE)?)?,
            signs: signs_from(read(&dir, SIGNS_FILE)?)?,
            choices: choices_from(read(&dir, CHOICES_FILE)?)?,
            open: read::<StateFile>(&dir, STATE_FILE)?.open,
            dir,
        })
    }

    pub(crate) fn game_type(&self, name: &str) -> Option<&GameType> {
        self.game_types
            .iter()
            .find(|game_type| game_type.name == name)
    }

    pub(crate) fn save_game_types(&self) -> Result<(), StoreError> {
        let game_types = self
            .game_types
            .iter()
            .map(|game_type| GameTypeEntry {
                name: game_type.name.clone(),
                players: game_type.players,
                min_players: (game_type.min_players != game_type.players)
                    .then_some(game_type.min_players),
                fill_wait_seconds: (game_type.fill_wait_seconds != DEFAULT_FILL_WAIT_SECONDS)
                    .then_some(game_type.fill_wait_seconds),
                enabled: game_type.enabled,
                kits: game_type
                    .kits
                    .iter()
                    .map(|kit| KitEntry {
                        name: kit.name.clone(),
                        format: kit.snapshot.format,
                        data: hex_encode(kit.snapshot.data.as_slice()),
                    })
                    .collect(),
            })
            .collect();
        write(&self.dir, GAME_TYPES_FILE, &GameTypesFile { game_types })
    }

    pub(crate) fn save_signs(&self) -> Result<(), StoreError> {
        let signs = self
            .signs
            .list()
            .iter()
            .map(|sign| {
                let (kind, game_type, kit) = match &sign.kind {
                    SignKind::Queue { game_type } => (SIGN_KIND_QUEUE, game_type, String::new()),
                    SignKind::Kit { game_type, kit } => (SIGN_KIND_KIT, game_type, kit.clone()),
                };
                SignEntry {
                    id: sign.id.clone(),
                    world: sign.pos.world.clone(),
                    x: sign.pos.x,
                    y: sign.pos.y,
                    z: sign.pos.z,
                    kind: kind.to_owned(),
                    game_type: game_type.clone(),
                    kit,
                }
            })
            .collect();
        write(
            &self.dir,
            SIGNS_FILE,
            &SignsFile {
                next_id: self.signs.next_id(),
                signs,
            },
        )
    }

    pub(crate) fn save_choices(&self) -> Result<(), StoreError> {
        let mut choices: Vec<ChoiceEntry> = self
            .choices
            .iter()
            .map(|((uuid, game_type), kit)| ChoiceEntry {
                uuid: uuid.to_string(),
                game_type: game_type.clone(),
                kit: kit.clone(),
            })
            .collect();
        choices.sort_by(|a, b| (&a.uuid, &a.game_type).cmp(&(&b.uuid, &b.game_type)));
        write(&self.dir, CHOICES_FILE, &ChoicesFile { choices })
    }

    pub(crate) fn save_state(&self) -> Result<(), StoreError> {
        write(&self.dir, STATE_FILE, &StateFile { open: self.open })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("game-orchestrator-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn everything_survives_a_round_trip() {
        let dir = temp_dir("round-trip");
        let mut store = Store::load(dir.clone()).unwrap();
        assert!(store.game_types.is_empty() && !store.open);
        store.game_types.push(GameType {
            name: "skywars".into(),
            players: 2,
            min_players: 2,
            fill_wait_seconds: DEFAULT_FILL_WAIT_SECONDS,
            enabled: false,
            kits: vec![Kit {
                name: "knight".into(),
                snapshot: InventorySnapshot {
                    format: 1,
                    data: [0, 15, 255, 16].into_iter().collect(),
                },
            }],
        });
        store.game_types.push(GameType {
            name: "hungergames".into(),
            players: 24,
            min_players: 4,
            fill_wait_seconds: 30,
            enabled: true,
            kits: Vec::new(),
        });
        let pos = SignPos {
            world: "lobby:main".into(),
            x: 1,
            y: 2,
            z: 3,
        };
        store.signs.register(
            pos,
            SignKind::Kit {
                game_type: "skywars".into(),
                kit: "knight".into(),
            },
        );
        store.choices.insert(
            (
                Uuid::parse("3f5c3a52-6c35-4d79-9d60-0a8b3c7f12aa").unwrap(),
                "skywars".into(),
            ),
            "knight".into(),
        );
        store.open = true;
        store.save_game_types().unwrap();
        store.save_signs().unwrap();
        store.save_choices().unwrap();
        store.save_state().unwrap();

        let loaded = Store::load(dir).unwrap();
        assert_eq!(loaded.game_types, store.game_types);
        assert_eq!(loaded.signs.list(), store.signs.list());
        assert_eq!(loaded.signs.next_id(), store.signs.next_id());
        assert_eq!(loaded.choices, store.choices);
        assert!(loaded.open);
    }

    #[test]
    fn invalid_files_name_the_file_and_the_cause() {
        for (file, text, cause) in [
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=2\nenabled=true\n[[game_types]]\nname='a'\nplayers=2\nenabled=true",
                "duplicate game type a",
            ),
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=1\nenabled=true",
                "at least 2",
            ),
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=4\nmin_players=5\nenabled=true",
                "min_players between 2 and 4",
            ),
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=4\nmin_players=2\nfill_wait_seconds=0\nenabled=true",
                "fill_wait_seconds of at least 1",
            ),
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=2\nenabled=true\n[[game_types.kits]]\nname='k'\nformat=1\ndata=''\n[[game_types.kits]]\nname='k'\nformat=1\ndata=''",
                "duplicate kit a/k",
            ),
            (
                SIGNS_FILE,
                "[[signs]]\nid='kit-1'\nworld='w'\nx=0\ny=0\nz=0\nkind='kit'\ngame_type='a'",
                "has no kit",
            ),
            (
                CHOICES_FILE,
                "[[choices]]\nuuid='nope'\ngame_type='a'\nkit='k'",
                "invalid uuid",
            ),
            (
                GAME_TYPES_FILE,
                "[[game_types]]\nname='a'\nplayers=2\nenabled=true\n[[game_types.kits]]\nname='k'\nformat=1\ndata='zz'",
                "has invalid data",
            ),
            (STATE_FILE, "open = [", ""),
        ] {
            let dir = temp_dir("invalid");
            fs::write(dir.join(file), text).unwrap();
            let message = Store::load(dir).unwrap_err().to_string();
            assert!(
                message.starts_with(file) && message.contains(cause),
                "{message}"
            );
        }
    }
}
