# Run Steel Bedwars

Extract the Linux x86-64 archive into an empty directory on the server. Run `./steel` from that directory. The archive includes the server executable, five native extensions and the Shorten map. On first startup, Steel creates the remaining server configuration and save data.

Players spawn in the glass waiting room at (0.5, 150, 50.5). Right-click a sign to join Solo, Doubles, Triples or Squads. Two players can start a Solo match. Six can start Triples. You can also join with `/queue join bedwars-solo` or `/queue join bedwars-triples`. Each match gets a fresh copy of the arena.

## Update an existing installation

For a server using the original bundle settings, run `stop` in the Steel console. Upload the update ZIP to the directory containing the existing `steel` executable, then run:

```sh
unzip -o steel-bedwars-update.zip
./steel
```

The update installs the executable and all five matching extensions. It includes the new lobby world, its spawn and signs, and Shorten’s corrected diamond generator positions. It leaves player profiles, statistics, Quick Buy preferences and queue open/closed state in place.

### Customized servers

Extract the update into a separate directory. Copy the executable and the five extension ZIPs together. Compare these files with your live configuration before copying them:

- In `config/worlds.toml`, the bundle registers `minecraft:lobby` as the default world for new arrivals. Keep any custom world registrations you still use. Players whose saved world is still registered can return to it.
- Copy `saves/minecraft/worlds/lobby/` to install the glass waiting room. If you already have a world with that name, keep your own save and choose which lobby your server should use.
- In `extensions/arena-manager/arenas.toml`, merge the bundled `[lobby]` settings for the round return point. For a custom lobby, stand at the intended return point and run `/arena lobby set adventure` as an operator.
- In `extensions/game-orchestrator/signs.toml`, merge the four sign registrations if using the glass lobby. Keep sign IDs unique and set `next_id` to at least the highest assigned queue sign number.
- In `extensions/bedwars/config.toml`, set the middle coordinate (Y) of all four `diamonds` entries for `shorten` to `100`. Keep your other arena definitions.

Start Steel from the server directory. Operators can use `/orchestrator close` and `/orchestrator open` to control the queues.

## Configure arenas

Shorten's inclusive building limits are X −112 to 112, Y 90 to 121 and Z −56 to 56. This covers the outer islands and bridge routes, with 14 blocks of building space above the highest island.

To add your own map, register a verified Steel world as another World Cloner template. In Arena Manager, set the template and consecutive spawn slots for each game type. In the Bedwars configuration, set the positions for beds, merchants, team spawns, forges and diamond and emerald generators.

When a queue has several maps, they rotate in the order of the matching arenas in `arena-manager/arenas.toml`. A `template` value in `[[game_types.arenas]]` overrides the game type's shared template for that arena. The arena's `name` must match its entry in the Bedwars configuration.
