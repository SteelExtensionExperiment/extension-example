# Steel Bedwars

Defend your bed, buy equipment and destroy the other teams' beds. You respawn after death while your bed is intact. The last team standing wins.

## Set up the server

Extract the server bundle into an empty directory and run `./steel` from there. It includes Steel, five extensions and the Shorten map. Players spawn in Shorten’s glass waiting room. Right-click a sign to join one of the four queues. [Installation and custom lobbies](server-data/INSTALL.md)

For an existing installation of the original bundle, the update ZIP includes the server, five extensions, the lobby and its queue signs. [Update instructions for stock and customized arenas](server-data/INSTALL.md#update-an-existing-installation)

To build the bundle yourself, run this command from the root of the Steel checkout.

```sh
python3 extension-example/bedwars/tools/package-server.py steel-bedwars.zip --update-output steel-bedwars-update.zip
```

| Mode | Command | Teams on Shorten |
| --- | --- | --- |
| Solo | `/queue join bedwars-solo` | 1 vs. 1 |
| Doubles | `/queue join bedwars-doubles` | 2 vs. 2 |
| Triples | `/queue join bedwars-triples` | 3 vs. 3 |
| Squads | `/queue join bedwars-squads` | 4 vs. 4 |

## During a match

Collect iron and gold at your base and emeralds in the middle. On Shorten's four outer islands, diamonds drop onto the lower platform beneath each roof at Y = 100. Right-click a merchant to buy items or team upgrades. The HUD shows each team's status and the next event. When your bed falls, a red title and a dragon growl warn your team that its next deaths are final.

Buying a better sword replaces your best lower-tier sword in its current slot. After a death, including a fall into the void, you respawn with a wooden sword. Team Sharpness applies to that sword. Purchased armor and shears carry over. Pickaxes and axes lose one tier, down to wood.

If your bed is intact when you die, you respawn at your base after a countdown, even if your bed falls during the countdown. If your bed was already gone when you died, you spectate for the rest of the match. During Sudden Death, the world border shrinks toward the middle.

## Add an arena

Define the map's team layout once in the Bedwars configuration. The `modes` table sets the team size for each queue. In Arena Manager, configure a spawn slot for every player in the queue. Register the saved Steel world as a template with World Cloner. Each match gets its own copy. [Example configuration](server-data/bedwars/config.toml) · [Map credits](server-data/CREDITS.md)

## Playtest with six players

1. Have all six players join `bedwars-triples`. Die while your bed is intact and check that you respawn at your own base. Have one player disconnect and rejoin while their team's bed is intact.
2. Destroy the opposing bed and eliminate the opposing team. Check each player's win or loss in the lobby.
3. For the capacity test, limit Arena Manager to two worlds and have all six players join `bedwars-solo`. Two pairs should play while the third waits. Destroy a bed in the first match and check that players in the second match can still respawn at their own beds. When a world becomes available, the waiting pair should start on a fresh map automatically.
