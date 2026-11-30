# Steel Bedwars

Beschützt euer Bett, kauft Ausrüstung und zerstört die Betten der anderen Teams. Solange euer Bett steht, kommt ihr nach dem Tod zurück. Das letzte verbleibende Team gewinnt.

## Server einrichten

Baut Host und Extension-Pakete aus demselben Steel-Checkout. Im äußeren Checkout:

```sh
cargo build --locked --release -p steel
python3 extension-example/bedwars/tools/package-server.py steel-bedwars.zip
```

Das Archiv enthält die Extensions, die Karte Shorten und ihre Konfiguration. Entpackt es im Arbeitsverzeichnis eines frischen Eventservers. Für einen bestehenden Server beschreibt die Installationsanleitung, welche Einstellungen ihr zusammenführen müsst. [Installation und Map-Konfiguration](server-data/INSTALL.md)

Startet den Server, setzt als Administrator am gewünschten Rückkehrpunkt mit `/arena lobby set adventure` die Lobby und öffnet die Queues mit `/orchestrator open`.

| Spiel | Befehl | Spieler auf Shorten |
| --- | --- | --- |
| Solo | `/queue join bedwars-solo` | 1 gegen 1 |
| Doubles | `/queue join bedwars-doubles` | 2 gegen 2 |
| Dreier | `/queue join bedwars-triples` | 3 gegen 3 |
| Squads | `/queue join bedwars-squads` | 4 gegen 4 |

## In der Runde

An eurer Basis bekommt ihr Eisen und Gold. Diamant- und Smaragdgeneratoren liegen auf den Außeninseln und in der Mitte. Per Rechtsklick auf **Itemshop** oder **Team-Upgrades** öffnet ihr den jeweiligen Laden. Das HUD zeigt den Status der Teams und das nächste Ereignis.

Nach einer normalen Niederlage im Kampf läuft ein Respawn-Countdown. War das Bett beim Tod bereits zerstört, schaut ihr für den Rest der Runde zu. Ein bereits verdienter Respawn bleibt erhalten, wenn das Bett während des Countdowns fällt. Bei Sudden Death zieht sich die Weltgrenze zur Mitte zusammen.

## Weitere Arenen

Das Teamlayout einer Karte steht einmal in der Bedwars-Konfiguration. Der Eintrag `modes` ordnet den Queues ihre Teamgrößen zu. Der Arena-Manager benötigt für jede Queue die passende Anzahl von Spawnplätzen, der World-Cloner eine gespeicherte Steel-Welt als Vorlage. Jede laufende Runde erhält eine eigene Kopie. [Beispielkonfiguration](server-data/bedwars/config.toml) · [Karten-Credits](server-data/CREDITS.md)

## Spieltest mit sechs Personen

1. Tretet zu sechst `bedwars-triples` bei. Prüft nach einem Tod mit intaktem Bett den Respawn an der eigenen Basis. Trennt kurz die Verbindung eines Spielers und verbindet ihn erneut, während sein Team noch ein Bett hat.
2. Baut das gegnerische Bett ab und besiegt das gegnerische Team. Prüft in der Lobby die Siege und Niederlagen für alle sechs Teilnehmer.
3. Begrenzt für den Kapazitätstest den Arena-Manager auf zwei Welten und tretet zu sechst `bedwars-solo` bei. Zwei Paare spielen, das dritte wartet. Zerstört ein Bett in der ersten Runde. Das zweite Paar muss an seinem eigenen Bett weiterhin respawnen können. Sobald eine Welt frei wird, soll das dritte Paar automatisch auf einer frischen Karte starten.
