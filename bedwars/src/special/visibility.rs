use crate::{api, lock, round::Life, session::Session};
use steel_extension_api::{PlayerId, Server};

/// Called after traps, so revealing an intruder takes effect in the same tick.
pub(crate) fn sync_armor(
    session: &Session,
    server: &Server<'_>,
    player: PlayerId,
) -> Result<(), String> {
    let id = player.uuid();
    if let Some(team) = session.active_team(player)
        && api(server.has_effect(player, "minecraft:invisibility".into()))?
    {
        let allowed = lock(&session.rules)
            .players
            .iter()
            .filter(|(_, other)| {
                other.team == team && matches!(other.life, Life::Playing | Life::Respawning { .. })
            })
            .map(|(&id, _)| id)
            .collect();
        api(server.set_armor_viewers(player, Some(allowed).into()))?;
        lock(&session.special).hidden_armor.insert(id, player);
    } else if lock(&session.special).hidden_armor.get(&id).copied() == Some(player) {
        api(server.set_armor_viewers(player, None.into()))?;
        lock(&session.special).hidden_armor.remove(&id);
    }
    Ok(())
}

pub(crate) fn clear_armor(session: &Session, server: &Server<'_>) {
    let hidden = std::mem::take(&mut lock(&session.special).hidden_armor);
    for player in hidden.into_values() {
        if api(server.player_location(player)).is_ok_and(|at| at.world.as_str() == session.world)
            && let Err(error) = api(server.set_armor_viewers(player, None.into()))
        {
            steel_extension_api::log::warn(format!(
                "Could not reset Bed Wars armor visibility: {error}"
            ));
        }
    }
}
