# Shorten erneut exportieren

Der Server lädt die fertige Vorlage in `server-data/world-cloner/templates/shorten`. Dieses Werkzeug ist für einen erneuten Export bei Änderungen am Steel-Speicherformat bestimmt.

1. Das in den [Karten-Credits](../../server-data/CREDITS.md) verlinkte Quellarchiv herunterladen.
2. In einer Python-Umgebung `nbtlib==2.0.4` installieren. Die Quelldatei wird anhand ihrer SHA-256-Prüfsumme geprüft.
3. Im Stammverzeichnis des Steel-Checkouts ausführen. Für die Zieldaten einen neuen Pfad verwenden.

```sh
python3 extension-example/bedwars/tools/exporter/extract.py /pfad/zur/karte.zip > /tmp/shorten.json
cargo run --locked --manifest-path extension-example/bedwars/tools/exporter/Cargo.toml -- /tmp/shorten.json /tmp/shorten-export
```

Der Exporter liest die Inseln und deren Platzierungen aus den Originalstrukturen, übernimmt Blockeigenschaften über Steels Registry und schreibt die Welt mit dem RegionManager. Die Lichtberechnung erfolgt beim Laden der Welt. Anschließend prüft das Werkzeug beide Team-Betten mit dem Template-Loader und die Unabhängigkeit zweier RAM-Klone. Den geprüften Weltordner samt `level.toml` und `region/` als Vorlage installieren.
