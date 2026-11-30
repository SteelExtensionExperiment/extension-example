# Re-export Shorten

The server loads the finished template from `server-data/world-cloner/templates/shorten`. Use the exporter to rebuild it when Steel's world storage format changes.

1. Download the source archive listed in the [map credits](../../server-data/CREDITS.md).
2. Install `nbtlib==2.0.4` in your Python environment. The extraction script verifies the archive's SHA-256 checksum.
3. Run the following commands from the root of the Steel checkout. Choose a new directory for the exported world.

```sh
python3 extension-example/bedwars/tools/exporter/extract.py /path/to/map.zip > /tmp/shorten.json
cargo run --locked --manifest-path extension-example/bedwars/tools/exporter/Cargo.toml -- /tmp/shorten.json /tmp/shorten-export
```

The exporter reads the original island structures and placements, resolves block properties through Steel's registry and writes the world with `RegionManager`. Steel calculates lighting when the world loads. The exporter then checks both team beds using the template loader and verifies that two in-memory clones are independent. Install the verified world directory, including `level.toml` and `region/`, as the template.
