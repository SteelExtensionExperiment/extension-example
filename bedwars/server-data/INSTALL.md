# Steel Bedwars starten

Entpacke das Linux-x86-64-Archiv in ein leeres Verzeichnis auf dem Server. Starte Steel aus diesem Verzeichnis mit `./steel`. Das Archiv enthält das ausführbare Programm, fünf native Extensions und die Karte Shorten. Beim ersten Start erzeugt Steel die übrige Serverkonfiguration und die Spielstände.

Die flache Lobby ist eingerichtet und alle vier Warteschlangen sind geöffnet. Zwei Spieler können mit `/queue join bedwars-solo` direkt eine Runde starten. Sechs Spieler verwenden `/queue join bedwars-triples`. Die Arena wird pro Match frisch geklont.

Für die Übernahme auf einen bestehenden Eventserver die Einstellungen in `config/worlds.toml` und unter `extensions/` mit dem vorhandenen Setup zusammenführen. Der mitgelieferte Lobby-Rückkehrpunkt gilt für die flache Welt des Pakets. Auf einer eigenen Lobbywelt setzt ein Operator am gewünschten Rückkehrpunkt `/arena lobby set adventure`. Die Warteschlangen lassen sich mit `/orchestrator close` schließen und mit `/orchestrator open` öffnen.

Die Bauzone von Shorten umfasst X −112 bis 112, Y 90 bis 121 und Z −56 bis 56, jeweils einschließlich. Das schließt die Außeninseln und die Brückenwege ein und lässt über der höchsten Insel 14 Blöcke Bauhöhe.

Für die eigene Karte eine geprüfte Steel-Welt als weitere Vorlage beim World-Cloner eintragen. Im Arena-Manager pro Spieltyp die Vorlage und fortlaufende Spawn-Slots konfigurieren. Die Betten und Händlerpositionen, Teamspawns, Schmieden, Diamanten- und Smaragdgeneratoren werden in der Bedwars-Konfiguration eingetragen.

Mehrere Karten für eine Queue werden in der Reihenfolge der passenden Arenen in `arena-manager/arenas.toml` gespielt. Im jeweiligen `[[game_types.arenas]]` darf `template = "vorlagenname"` die gemeinsame Vorlage des Spieltyps überschreiben. Der `name` der Arena muss dem Eintrag in der Bedwars-Konfiguration entsprechen.
