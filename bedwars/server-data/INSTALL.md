# Run Steel Bedwars

Extract the Linux x86-64 archive into an empty directory on the server. Run `./steel` from that directory. The archive includes the server executable, five native extensions and the Shorten map. On first startup, Steel creates the remaining server configuration and save data.

The flat lobby is ready and all four queues are open. Two players can start a match with `/queue join bedwars-solo`. For six players, use `/queue join bedwars-triples`. Every match gets a fresh copy of the arena.

## Update an existing installation

Stop Steel before applying the update ZIP for the original Bedwars server bundle. It contains two files. The native extension in `extensions/bedwars.zip` provides the English in-game text. The arena configuration in `extensions/bedwars/config.toml` places Shorten's four diamond drops on the lower platforms beneath the roofs at Y = 100.

- If you use the original bundle configuration, extract both files into your server directory, keeping their paths.
- If you have customized your arenas, replace `extensions/bedwars.zip` and edit your existing `extensions/bedwars/config.toml`. In the `[[arenas]]` entry named `shorten`, set the middle coordinate (Y) of all four `diamonds` entries to `100`. Keep your existing X and Z coordinates and all other arena settings.

Restart Steel to load the update.

To add Bedwars to another event server, merge the settings in `config/worlds.toml` and `extensions/` with your existing configuration. The bundled lobby return point is for the flat world. In a custom lobby, stand at the intended return point and run `/arena lobby set adventure` as an operator. Use `/orchestrator close` and `/orchestrator open` to close and reopen the queues.

## Configure arenas

Shorten's inclusive building limits are X −112 to 112, Y 90 to 121 and Z −56 to 56. This covers the outer islands and bridge routes, with 14 blocks of building space above the highest island.

To add your own map, register a verified Steel world as another World Cloner template. In Arena Manager, set the template and consecutive spawn slots for each game type. In the Bedwars configuration, set the positions for beds, merchants, team spawns, forges and diamond and emerald generators.

When a queue has several maps, they rotate in the order of the matching arenas in `arena-manager/arenas.toml`. A `template` value in `[[game_types.arenas]]` overrides the game type's shared template for that arena. The arena's `name` must match its entry in the Bedwars configuration.
