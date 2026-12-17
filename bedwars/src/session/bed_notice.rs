use steel_extension_api::{PlayerId, Server, effects::SoundCategory, text::Text};

use super::{Session, hud::team_color};
use crate::{api, lock, round::Life};

impl Session {
    pub fn notify_bed_destroyed(
        &self,
        server: &Server<'_>,
        team: usize,
        breaker: Option<PlayerId>,
    ) {
        const FADE_IN: i32 = 4;
        const STAY: i32 = 55;
        const FADE_OUT: i32 = 12;

        let (name, tint) = team_color(&self.arena.teams[team].color);
        let enemy_bed = Text::new(format!("{name} Bed Destroyed"))
            .color(tint)
            .bold(true)
            .to_json();
        let your_bed = Text::new("BED DESTROYED!")
            .color("red")
            .bold(true)
            .to_json();
        let players: Vec<_> = lock(&self.rules)
            .players
            .iter()
            .filter(|(_, member)| !matches!(member.life, Life::Left | Life::Disconnected))
            .filter(|(_, member)| breaker.is_some() || member.team == team)
            .map(|(&id, member)| (id, member.team == team))
            .collect();

        for (id, defending) in players {
            let Some(player) = Option::from(server.player_by_uuid(id)) else {
                continue;
            };
            let (title, subtitle, sound) = if defending {
                (
                    &your_bed,
                    "Your next death is final.",
                    Some("minecraft:entity.ender_dragon.growl"),
                )
            } else if breaker.is_some_and(|who| who.uuid() == id) {
                (
                    &enemy_bed,
                    "You destroyed their bed!",
                    Some("minecraft:entity.experience_orb.pickup"),
                )
            } else {
                (&enemy_bed, "Their next death is final.", None)
            };
            if let Err(error) = api(server.send_title(
                player,
                title.as_str().into(),
                subtitle.into(),
                FADE_IN,
                STAY,
                FADE_OUT,
            )) {
                steel_extension_api::log::warn(format!(
                    "Could not send the bed title to {id}: {error}"
                ));
            }
            if let Some(sound) = sound
                && let Err(error) = api(server.play_sound_to(
                    player,
                    sound.into(),
                    SoundCategory::Players,
                    1.0,
                    1.0,
                ))
            {
                steel_extension_api::log::warn(format!(
                    "Could not play the bed sound for {id}: {error}"
                ));
            }
        }
    }
}
