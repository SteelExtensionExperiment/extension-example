use crate::{
    host::LiveHost,
    runtime::{Context, Request},
    state::ArenaManager,
};
use arena_manager_api::{
    MatchId,
    managed::{ManagedMatches, PlayerOutcome},
};
use steel_extension_api::{
    ApiResult, Server,
    players::Uuid,
    stabby::{self, str::Str, string::String as ApiString, vec::Vec as ApiVec},
};

pub struct ManagedService;

#[stabby::export(callback)]
impl ManagedMatches for ManagedService {
    extern "C" fn register_game(&self, game_type: Str<'_>) -> ApiResult<()> {
        ArenaManager::get()
            .and_then(|manager| manager.runtime().register_game(game_type.as_str()))
            .map_err(ApiString::from)
            .into()
    }
    extern "C" fn start<'a>(
        &self,
        server: Server<'a>,
        game_type: Str<'_>,
        players: ApiVec<Uuid>,
    ) -> ApiResult<MatchId> {
        ArenaManager::get()
            .and_then(|manager| {
                let mut runtime = manager.runtime();
                let store = manager.store();
                runtime.start_match(
                    &LiveHost {
                        server: &server,
                        lifecycle: manager.lifecycle,
                    },
                    &Context {
                        store: &store,
                        config: &manager.config,
                    },
                    &Request {
                        game_type: game_type.as_str(),
                        players: players.iter().map(|uuid| (*uuid, None)).collect(),
                        managed: true,
                    },
                )
            })
            .map_err(ApiString::from)
            .into()
    }
    extern "C" fn eliminate(&self, id: MatchId, player: Uuid, departed: bool) -> ApiResult<()> {
        let result = ArenaManager::get().and_then(|manager| {
            let released = manager.runtime().eliminate(id, player, departed)?;
            if released {
                let result = steel_extension_api::hooks::do_action(
                    &arena_manager_api::managed::PlayerDeparted { id, player },
                );
                result.match_owned(|()| (), |error| steel_extension_api::log::warn(&error));
            }
            Ok(())
        });
        result.map_err(ApiString::from).into()
    }
    extern "C" fn finish<'a>(
        &self,
        _server: Server<'a>,
        id: MatchId,
        outcomes: ApiVec<PlayerOutcome>,
    ) -> ApiResult<()> {
        ArenaManager::get()
            .and_then(|manager| {
                manager
                    .runtime()
                    .complete_managed(id, Ok(outcomes.iter().copied().collect()))
            })
            .map_err(ApiString::from)
            .into()
    }
    extern "C" fn abort<'a>(
        &self,
        _server: Server<'a>,
        id: MatchId,
        reason: Str<'_>,
    ) -> ApiResult<()> {
        ArenaManager::get()
            .and_then(|manager| {
                manager
                    .runtime()
                    .complete_managed(id, Err(reason.to_string()))
            })
            .map_err(ApiString::from)
            .into()
    }
}
