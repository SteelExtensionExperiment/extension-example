# Shorten installieren

1. Den Steel-Server aus demselben Bedwars-Checkout mit `cargo build --locked --release -p steel` bauen. Server und Extension-Pakete verwenden eine gemeinsame native Schnittstelle.
2. Mit `python3 extension-example/bedwars/tools/package-server.py steel-bedwars.zip` das Serverpaket für die lokale Plattform bauen. Den Server stoppen und auf einem frischen Eventserver das Archiv im Arbeitsverzeichnis des Servers entpacken. Es enthält die fünf nativen Extension-Pakete, die Weltvorlage und die eingemessene Konfiguration.
3. Auf einem bestehenden Eventserver die jeweiligen TOML-Einträge mit den vorhandenen Einstellungen zusammenführen. Die Spieltypen heißen `bedwars-solo`, `bedwars-doubles`, `bedwars-triples` und `bedwars-squads`. Die gemeinsame Weltvorlage liegt unter `extensions/world-cloner/templates/shorten/`.
4. Den neu gebauten Server starten. Mit `/worldcloner templates` prüfen, dass `shorten` bereit ist. Auf einem neuen Server als Administrator an einem sicheren Rückkehrpunkt in der Lobby `/arena lobby set adventure` ausführen. Anschließend die Warteschlangen mit `/orchestrator open` öffnen.
5. Zum ersten Test treten zwei Spieler mit `/queue join bedwars-solo` bei. Für 3v3 verwenden alle sechs `/queue join bedwars-triples`. Die Arena wird pro Match frisch geklont.

Die Bauzone von Shorten umfasst X −112 bis 112, Y 90 bis 121 und Z −56 bis 56, jeweils einschließlich. Das schließt die Außeninseln und die Brückenwege ein und lässt über der höchsten Insel 14 Blöcke Bauhöhe.

Für die eigene Karte eine geprüfte Steel-Welt als weitere Vorlage beim World-Cloner eintragen. Im Arena-Manager pro Spieltyp die Vorlage und fortlaufende Spawn-Slots konfigurieren. Die Betten und Händlerpositionen, Teamspawns, Schmieden, Diamanten- und Smaragdgeneratoren werden in der Bedwars-Konfiguration eingetragen.
