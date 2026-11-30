//! Matches whose gameplay, equipment and results are controlled by an extension.
use super::{MatchId, Outcome, Uuid};
use steel_extension_api::{
    ApiResult, Server, services,
    stabby::{self, str::Str, vec::Vec as ApiVec},
};

pub const MANAGED_MATCHES: &str = "arena-manager:managed_matches/v1";

#[stabby::stabby]
#[derive(Debug, Clone, Copy)]
pub struct PlayerOutcome {
    pub uuid: Uuid,
    pub outcome: Outcome,
}

#[stabby::stabby(checked)]
pub trait ManagedMatches: Send + Sync {
    /// Claims a game type during extension initialization.
    extern "C" fn register_game(&self, game_type: Str<'_>) -> ApiResult<()>;
    /// Starts a match with an exclusive world and mode-owned equipment.
    extern "C" fn start<'a>(
        &self,
        server: Server<'a>,
        game_type: Str<'_>,
        players: ApiVec<Uuid>,
    ) -> ApiResult<MatchId>;
    /// Completes a running match, returning all online participants to the lobby.
    extern "C" fn finish<'a>(
        &self,
        server: Server<'a>,
        id: MatchId,
        outcomes: ApiVec<PlayerOutcome>,
    ) -> ApiResult<()>;
    /// Releases the world and reports a technical failure without awarding a result.
    extern "C" fn abort<'a>(
        &self,
        server: Server<'a>,
        id: MatchId,
        reason: Str<'_>,
    ) -> ApiResult<()>;
}

pub type DynManagedMatches = stabby::dynptr!(stabby::boxed::Box<dyn ManagedMatches + Send + Sync>);

/// Resolves the managed match service.
///
/// # Errors
/// Returns an error when the service is missing or incompatible.
pub fn matches() -> Result<&'static DynManagedMatches, String> {
    services::get(MANAGED_MATCHES)
}
