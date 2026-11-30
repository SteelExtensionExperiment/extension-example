#![recursion_limit = "256"]

//! Bedwars for the Steel event server.
mod config;
mod economy;
mod gameplay;
mod glass;
mod round;
mod session;
mod shop;
mod special;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

#[expect(
    clippy::disallowed_types,
    reason = "The standalone extension keeps its synchronization private and has no steel-utils dependency."
)]
pub(crate) type Mutex<T> = std::sync::Mutex<T>;

use arena_manager_api::{
    MatchInfo, MatchState, MatchesDyn,
    managed::{self, ManagedMatchesDyn},
};
use steel_extension_api::{
    ApiResult, ExtensionContext, Hooks, Server,
    menus::MenuClick,
    stabby::{self, string::String as ApiString},
};

use config::Settings;
use session::Session;
use shop::Shop;

static GAME: OnceLock<Game> = OnceLock::new();

pub(crate) fn api<T>(result: impl Into<Result<T, ApiString>>) -> Result<T, String> {
    result.into().map_err(|error| error.to_string())
}

pub(crate) fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Game {
    settings: Settings,
    shop: Shop,
    arena_chunks: Mutex<BTreeMap<u64, ArenaChunks>>,
    sessions: Mutex<BTreeMap<u64, Arc<Session>>>,
}

struct ArenaChunks {
    world: String,
    requested_at: u64,
    lease: steel_extension_api::worlds::ChunkLease,
}

impl Game {
    fn world(&self, key: &str) -> Option<Arc<Session>> {
        lock(&self.sessions)
            .values()
            .find(|s| s.world == key)
            .map(Arc::clone)
    }

    fn chunks_ready(
        &self,
        server: &Server<'_>,
        info: &MatchInfo,
        arena: &config::Arena,
        tick: u64,
    ) -> Result<bool, String> {
        use std::collections::btree_map::Entry;
        const LOAD_TIMEOUT: u64 = 60 * round::TICKS_PER_SECOND;

        let mut leases = lock(&self.arena_chunks);
        let chunks = match leases.entry(info.id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let key = info.world.as_str();
                let markers = arena.required_chunks();
                let lease = server.with_world(key, |world| {
                    api(world.request_block_chunks(markers.into_iter().collect()))
                })??;
                entry.insert(ArenaChunks {
                    world: key.to_owned(),
                    requested_at: tick,
                    lease,
                })
            }
        };
        if chunks.lease.is_ready() {
            return Ok(true);
        }
        if tick.saturating_sub(chunks.requested_at) >= LOAD_TIMEOUT {
            return Err(format!(
                "Arena {} did not load within 60 seconds.",
                arena.name
            ));
        }
        Ok(false)
    }

    fn session(
        &'static self,
        server: &Server<'_>,
        info: &MatchInfo,
        tick: u64,
    ) -> Result<Option<Arc<Session>>, String> {
        if let Some(session) = lock(&self.sessions).get(&info.id).map(Arc::clone) {
            return Ok(Some(session));
        }

        let Some(arena) = self.settings.arenas.iter().find(|a| {
            a.modes.contains_key(info.game_type.as_str()) && a.name == info.arena.as_str()
        }) else {
            if self
                .settings
                .arenas
                .iter()
                .any(|a| a.modes.contains_key(info.game_type.as_str()))
            {
                return Err(format!(
                    "No configuration found for arena {}",
                    info.arena.as_str()
                ));
            }
            return Ok(None);
        };

        if !self.chunks_ready(server, info, arena, tick)? || info.state != MatchState::Running {
            return Ok(None);
        }

        let session = Arc::new(Session::start(arena, info, server, tick)?);
        lock(&self.sessions).insert(info.id, Arc::clone(&session));
        Ok(Some(session))
    }
}

fn pre_init(mut hooks: Hooks<'_>) -> ApiResult<()> {
    if let Err(error) = hooks.on_content(glass::register) {
        return Err(ApiString::from(error)).into();
    }
    gameplay::register(&mut hooks);
    special::register(&mut hooks);
    hooks.register_server_tick(tick);
    hooks.on_shutdown(|_| {
        if let Some(game) = GAME.get()
            && let Err(error) = game.shop.shutdown()
        {
            eprintln!("Bed Wars: {error}");
        }
    });
    Ok(()).into()
}

fn init(context: ExtensionContext<'_>) -> ApiResult<()> {
    let result = (|| {
        let config = context.config();
        let settings = Settings::parse(config.as_str())?;
        let games: BTreeSet<_> = settings
            .arenas
            .iter()
            .flat_map(|arena| arena.modes.keys().map(String::as_str))
            .collect();
        for game in games {
            api(managed::matches()?.register_game(game.into()))?;
        }
        let game = Game {
            settings,
            shop: Shop::new(std::path::Path::new(context.data_directory().as_str()))?,
            sessions: Mutex::default(),
            arena_chunks: Mutex::default(),
        };
        GAME.set(game)
            .map_err(|_| "Bed Wars was initialized twice.".to_owned())
    })();
    result.map_err(ApiString::from).into()
}

#[stabby::export(callback)]
fn tick(server: Server<'_>, tick: u64) {
    if let Some(game) = GAME.get()
        && let Err(error) = advance(game, &server, tick)
    {
        eprintln!("Bed Wars: {error}");
    }
}

fn advance(game: &'static Game, server: &Server<'_>, tick: u64) -> Result<(), String> {
    let matches = arena_manager_api::matches()?.matches(*server);
    let managed = managed::matches()?;
    let mut running = BTreeSet::new();
    for info in matches
        .iter()
        .filter(|info| matches!(info.state, MatchState::Starting | MatchState::Running))
    {
        running.insert(info.id);
        let result = game.session(server, info, tick).and_then(|session| {
            if let Some(session) = session {
                let outcomes = session.advance(server, tick)?;
                session.report_eliminations()?;
                if let Some(outcomes) = outcomes {
                    api(managed.finish(*server, info.id, outcomes.into_iter().collect()))?;
                }
            }
            Ok(())
        });

        if let Err(error) = result
            && info.state == MatchState::Running
        {
            eprintln!("Bed Wars match #{}: {error}", info.id);
            api(managed.abort(*server, info.id, error.as_str().into()))?;
        }
    }

    lock(&game.arena_chunks).retain(|key, _| running.contains(key));
    let closed = {
        let mut sessions = lock(&game.sessions);
        sessions
            .extract_if(.., |id, _| !running.contains(id))
            .map(|(_, session)| session)
            .collect::<Vec<_>>()
    };
    for session in closed {
        session.clear_hud(server, &game.shop);
    }
    Ok(())
}

pub(crate) fn purchase(server: &Server<'_>, click: MenuClick) {
    let result = (|| {
        let Some(game) = GAME.get() else {
            return Ok(());
        };
        let location = api(server.player_location(click.player))?;
        let Some(session) = game.world(location.world.as_str()) else {
            return Ok(());
        };
        session.purchase(&game.shop, server, click)
    })();

    if let Err(error) = result
        && let Err(send_error) = api(server.send_message(click.player, error.as_str().into()))
    {
        eprintln!("Bed Wars shop: {send_error}");
    }
}

steel_extension_api::export_extension! {
    name: "bedwars",
    version: "0.1.0",
    depends: ["arena-manager"],
    soft_depends: [],
    pre_init: pre_init,
    init: init,
}
