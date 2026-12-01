//! Tick-driven player transfers and temporary domain retirement.

use std::task::Poll;

use steel_extension_api::{
    ApiResult, Operation, PlayerId, Server,
    stabby::{self, option::Option as ApiOption, str::Str},
};

/// Service provided by the Minigame extension.
pub const LIFECYCLE: &str = "minigame:lifecycle/v1";

/// Where the player must load before game setup can continue.
#[stabby::stabby]
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Destination<'a> {
    Domain(Str<'a>),
    World(Str<'a>),
    /// Select the world's spawn even if the player is already in that world.
    WorldSpawn(Str<'a>),
}

/// Namespace of a world key.
pub fn domain_of(world: &str) -> &str {
    world.split_once(':').map_or(world, |(domain, _)| domain)
}

#[stabby::stabby]
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferProgress {
    Pending,
    Queued,
    Arrived,
}

/// Track one player's transfer to a single destination.
#[stabby::stabby]
#[derive(Debug, Default)]
pub struct Transfer {
    requested: bool,
}

impl Transfer {
    pub fn requested(&self) -> bool {
        self.requested
    }

    /// Drive the same transfer logic against the server or an alternate host.
    /// Supply the current world only when the player is ready there.
    pub fn advance_with<E>(
        &mut self,
        destination: Destination<'_>,
        current_world: Option<&str>,
        queue: impl FnOnce(Destination<'_>) -> Result<(), E>,
    ) -> Result<TransferProgress, E> {
        let force_spawn = matches!(destination, Destination::WorldSpawn(_)) && !self.requested;
        if !force_spawn {
            let Some(world) = current_world else {
                return Ok(TransferProgress::Pending);
            };
            let arrived = match destination {
                Destination::Domain(target) => domain_of(world) == target.as_str(),
                Destination::World(target) | Destination::WorldSpawn(target) => {
                    world == target.as_str()
                }
            };
            if arrived {
                return Ok(TransferProgress::Arrived);
            }
        }
        if self.requested {
            return Ok(TransferProgress::Pending);
        }
        queue(destination)?;
        self.requested = true;
        Ok(TransferProgress::Queued)
    }
}

/// Start retirement or poll its pending operation once. A failed operation is
/// cleared so the next call can retry. Stop polling after this returns `true`.
pub fn advance_retirement<O: Copy, E>(
    pending: &mut Option<O>,
    start: impl FnOnce() -> Result<O, E>,
    poll: impl FnOnce(O) -> Poll<Result<(), E>>,
) -> Result<bool, E> {
    let Some(operation) = *pending else {
        *pending = Some(start()?);
        return Ok(false);
    };
    match poll(operation) {
        Poll::Pending => Ok(false),
        Poll::Ready(result) => {
            *pending = None;
            result.map(|()| true)
        }
    }
}

#[stabby::stabby(checked)]
pub trait Lifecycle: Send + Sync {
    /// Request a move at most once and wait for the player to load the destination.
    /// Pass the player's current world when available and loaded.
    extern "C" fn transfer<'a, 'server>(
        &self,
        server: &'a Server<'server>,
        player: PlayerId,
        transfer: &'a mut Transfer,
        destination: Destination<'a>,
        current_world: ApiOption<Str<'a>>,
    ) -> ApiResult<TransferProgress>;

    /// Start or advance retirement after the game is done with a temporary domain.
    /// Keep the pending operation private to this call sequence.
    extern "C" fn retire_domain<'a, 'server>(
        &self,
        server: &'a Server<'server>,
        domain: Str<'a>,
        pending: &'a mut ApiOption<Operation>,
    ) -> ApiResult<bool>;
}

pub type DynLifecycle = stabby::dynptr!(stabby::boxed::Box<dyn Lifecycle + Send + Sync>);
