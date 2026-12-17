use std::task::Poll;

use minigame_api::lifecycle::{
    Destination, Lifecycle, Transfer, TransferProgress, advance_retirement,
};
use steel_extension_api::{
    ApiResult, Operation, OperationState, PlayerId, Server,
    stabby::{self, option::Option as ApiOption, str::Str, string::String as ApiString},
};

pub(super) struct LifecycleService;

#[stabby::export(callback)]
impl Lifecycle for LifecycleService {
    fn transfer<'a, 'server>(
        &self,
        server: &'a Server<'server>,
        player: PlayerId,
        transfer: &'a mut Transfer,
        destination: Destination<'a>,
        current_world: ApiOption<Str<'a>>,
    ) -> ApiResult<TransferProgress> {
        advance_transfer(
            server,
            player,
            transfer,
            destination,
            current_world.as_ref().copied().map(Str::as_str),
        )
        .into()
    }

    fn retire_domain<'a, 'server>(
        &self,
        server: &'a Server<'server>,
        domain: Str<'a>,
        pending: &'a mut ApiOption<Operation>,
    ) -> ApiResult<bool> {
        let mut operation = pending.as_ref().copied();
        let result = retire_domain(server, domain.as_str(), &mut operation);
        *pending = operation.into();
        result.into()
    }
}

pub(super) fn advance_transfer(
    server: &Server<'_>,
    player: PlayerId,
    transfer: &mut Transfer,
    destination: Destination<'_>,
    current_world: Option<&str>,
) -> Result<TransferProgress, ApiString> {
    transfer.advance_with(destination, current_world, |destination| {
        match destination {
            Destination::Domain(domain) => server.switch_domain(player, domain),
            Destination::World(world) | Destination::WorldSpawn(world) => {
                server.select_world(player, world)
            }
        }
        .match_owned(Ok, Err)
    })
}

pub(super) fn operation_status(
    server: &Server<'_>,
    operation: Operation,
) -> Result<Poll<Result<(), ApiString>>, ApiString> {
    let status = server.operation_status(operation).match_owned(Ok, Err)?;
    Ok(match status.state {
        OperationState::Pending => Poll::Pending,
        OperationState::Ready => Poll::Ready(Ok(())),
        OperationState::Failed => Poll::Ready(Err(status.value)),
    })
}

pub(super) fn retire_domain(
    server: &Server<'_>,
    domain: &str,
    pending: &mut Option<Operation>,
) -> Result<bool, ApiString> {
    advance_retirement(
        pending,
        || {
            server
                .destroy_temporary_domain(domain.into())
                .match_owned(Ok, Err)
        },
        |operation| {
            operation_status(server, operation).unwrap_or_else(|error| Poll::Ready(Err(error)))
        },
    )
}
