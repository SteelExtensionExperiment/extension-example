use super::Session;
use crate::{
    api, lock,
    round::{Life, Member, Round, TICKS_PER_SECOND},
    shop::Shop,
};
use steel_extension_api::{PlayerId, Server, text::Text};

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
                eprintln!("Could not send a Bed Wars message to {id}: {error}");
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
                    steel_extension_api::log::warn(format!(
                        "Could not clear the Bed Wars sidebar for {id}: {error}"
                    ));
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
        let next_event = lock(&self.economy).next_event(tick);
        let lines = {
            let round = lock(&self.rules);
            sidebar_lines(
                &round,
                &round.players[&player.uuid()],
                self.arena.teams.iter().map(|base| base.color.as_str()),
                next_event,
                tick,
            )
        };
        let title = Text::new("BED WARS").color("gold").bold(true).to_json();
        api(server.set_sidebar(
            player,
            title.as_str().into(),
            lines
                .into_iter()
                .map(|line| line.to_json().into())
                .collect(),
        ))
    }
}

fn sidebar_lines<'a>(
    round: &Round,
    member: &Member,
    colors: impl Iterator<Item = &'a str>,
    next_event: Option<(&str, u64)>,
    tick: u64,
) -> Vec<Text> {
    const MAX_SIDEBAR_LINES: usize = 15;
    let phase = match next_event {
        Some((name, seconds)) => Text::new(name)
            .color("aqua")
            .append(Text::new(" in ").color("gray"))
            .append(
                Text::new(format!("{}:{:02}", seconds / 60, seconds % 60))
                    .color("yellow")
                    .bold(true),
            ),
        None => Text::new("Game Over").color("gold").bold(true),
    };
    let mut lines = vec![phase, Text::default()];
    let status = match member.life {
        Life::Respawning { ready_at } => {
            let seconds = ready_at.saturating_sub(tick).div_ceil(TICKS_PER_SECOND);
            Some(Text::new(format!("Respawning in {seconds}s")).color("yellow"))
        }
        Life::Eliminated => Some(Text::new("Spectating").color("gray").italic(true)),
        _ => None,
    };
    let stats = [
        ("Kills", member.score.kills),
        ("Final Kills", member.score.finals),
        ("Beds Broken", member.score.beds),
    ];
    // Keep team rows stable when this player starts or finishes respawning.
    let team_rows = MAX_SIDEBAR_LINES - lines.len() - 1 - stats.len() - 1;
    let per_row = round.teams.len().div_ceil(team_rows);
    let mut survivors = vec![0; round.teams.len()];
    for player in round
        .players
        .values()
        .filter(|player| player.life.survives())
    {
        survivors[player.team] += 1;
    }
    let mut teams = colors
        .zip(&round.teams)
        .enumerate()
        .map(|(index, (color, team))| {
            let (name, tint) = team_color(color);
            let mut label = Text::new(name).color(tint);
            if index == member.team {
                label = label.append(Text::new(" (You)").color("white"));
            }
            let state = match (survivors[index], team.has_bed) {
                (0, _) => Text::new("Eliminated").color("gray"),
                (_, true) => Text::new("Bed intact").color("green"),
                (remaining, false) => Text::new(format!("{remaining} left")).color("yellow"),
            };
            label
                .append(Text::new(" · ").color("dark_gray"))
                .append(state)
        });
    while let Some(mut row) = teams.next() {
        for other in teams.by_ref().take(per_row - 1) {
            row = row
                .append(Text::new("  |  ").color("dark_gray"))
                .append(other);
        }
        lines.push(row);
    }
    lines.push(Text::default());
    for (label, value) in stats {
        lines.push(
            Text::new(format!("{label}  "))
                .color("gray")
                .append(Text::new(value.to_string()).color("white")),
        );
    }
    lines.extend(status);
    lines
}

// Use named chat colors supported by the sidebar renderer.
pub(super) fn team_color(dye: &str) -> (&str, &'static str) {
    match dye {
        "white" => ("White", "white"),
        "orange" => ("Orange", "gold"),
        "magenta" => ("Magenta", "light_purple"),
        "light_blue" => ("Light Blue", "aqua"),
        "yellow" => ("Yellow", "yellow"),
        "lime" => ("Lime", "green"),
        "pink" => ("Pink", "light_purple"),
        "gray" => ("Gray", "gray"),
        "light_gray" => ("Light Gray", "white"),
        "cyan" => ("Cyan", "dark_aqua"),
        "purple" => ("Purple", "dark_purple"),
        "blue" => ("Blue", "blue"),
        "brown" => ("Brown", "gold"),
        "green" => ("Green", "green"),
        "red" => ("Red", "red"),
        "black" => ("Black", "gray"),
        _ => (dye, "white"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steel_extension_api::players::Uuid;

    #[test]
    fn earned_respawn_counts_as_a_survivor_after_its_teams_bed_breaks() {
        let ids = [1, 2].map(|id| Uuid { bytes: [id; 16] });
        let mut round = Round::new(&ids, 2, 1).unwrap();
        round.death(ids[1], Some(ids[0]), 0);
        assert!(round.break_bed(ids[0], 1));
        let show = |viewer| {
            sidebar_lines(
                &round,
                &round.players[&viewer],
                ["red", "blue"].into_iter(),
                Some(("Diamond II", 360)),
                1,
            )
            .iter()
            .map(Text::plain)
            .collect::<Vec<_>>()
        };
        let attacker = show(ids[0]);
        assert_eq!(&attacker[2..4], ["Red (You) · Bed intact", "Blue · 1 left"]);
        assert_eq!(
            &attacker[5..],
            ["Kills  1", "Final Kills  0", "Beds Broken  1"]
        );
        let defender = show(ids[1]);
        assert_eq!(defender[3], "Blue (You) · 1 left");
        assert_eq!(defender.last().unwrap(), "Respawning in 5s");
    }

    #[test]
    fn full_color_roster_fits_with_team_status_stats_and_spectator_status() {
        let colors = [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "gray",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ];
        let ids: Vec<_> = (0..16).map(|id| Uuid { bytes: [id; 16] }).collect();
        let mut round = Round::new(&ids, colors.len(), 1).unwrap();
        round.remove_bed(0);
        round.remove_bed(1);
        round.death(ids[0], Some(ids[1]), 0);
        let lines = sidebar_lines(
            &round,
            &round.players[&ids[0]],
            colors.into_iter(),
            Some(("Emerald II", 65)),
            0,
        );
        let plain: Vec<_> = lines.iter().map(Text::plain).collect();
        assert_eq!(plain.len(), 15);
        assert_eq!(plain[0], "Emerald II in 1:05");
        assert_eq!(plain[2], "White (You) · Eliminated  |  Orange · 1 left");
        assert!(plain.iter().any(|line| line.contains("Black · Bed intact")));
        assert_eq!(plain.last().unwrap(), "Spectating");
    }
}
