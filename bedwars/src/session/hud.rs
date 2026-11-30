use super::Session;
use crate::{
    api, lock,
    round::{Life, TICKS_PER_SECOND},
    shop::Shop,
};
use steel_extension_api::{PlayerId, Server};

impl Session {
    pub fn announce(&self, server: &Server<'_>, message: &str) {
        let ids = lock(&self.rules)
            .players
            .iter()
            .filter(|(_, member)| member.life != Life::Left)
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        for id in ids {
            let Some(player) = Option::from(server.player_by_uuid(id)) else {
                continue;
            };
            if let Err(error) = api(server.send_message(player, message.into())) {
                eprintln!("Bedwars-Nachricht für {id}: {error}");
            }
        }
    }

    pub fn clear_hud(&self, server: &Server<'_>, shop: &Shop) {
        crate::special::clear_armor(self, server);
        let ids = lock(&self.rules)
            .players
            .iter()
            .filter(|(_, member)| member.life != Life::Left)
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        for id in ids {
            if let Some(player) = Option::from(server.player_by_uuid(id)) {
                shop.forget(player);
                if let Err(error) = api(server.clear_sidebar(player)) {
                    steel_extension_api::log::warn(format!("Bedwars-Anzeige für {id}: {error}"));
                }
            }
        }
    }

    pub(super) fn hud(
        &self,
        server: &Server<'_>,
        player: PlayerId,
        tick: u64,
    ) -> Result<(), String> {
        let mut lines = vec![lock(&self.economy).next_event(tick)];
        {
            let round = lock(&self.rules);
            for (index, base) in self.arena.teams.iter().enumerate() {
                let remaining = round
                    .players
                    .values()
                    .filter(|p| p.team == index && p.life.survives())
                    .count();
                let status = if round.teams[index].has_bed {
                    "Bett".to_owned()
                } else {
                    format!("{remaining} übrig")
                };
                lines.push(format!("{} · {status}", base.color));
            }
            let member = &round.players[&player.uuid()];
            lines.push(format!(
                "Kills {} · Finals {} · Betten {}",
                member.score.kills, member.score.finals, member.score.beds
            ));
            if let Life::Respawning { ready_at } = member.life {
                lines.push(format!(
                    "Respawn in {} s",
                    ready_at.saturating_sub(tick).div_ceil(TICKS_PER_SECOND)
                ));
            }
        }
        api(server.set_sidebar(
            player,
            "Bedwars".into(),
            lines.into_iter().map(Into::into).collect(),
        ))
    }
}
