# Agentic DAW

Station audio open source en Rust avec une interface locale et un serveur MCP intégrés. L’interface et le client MCP travaillent sur le même arrangement et partagent l’historique d’édition.

## Démarrer

Le MVP cible Windows x64 et macOS sur Apple Silicon ou Intel. Le moteur tourne en local. L’interface s’ouvre dans le navigateur et le serveur MCP utilise la même adresse sur les deux plateformes.

| Système | Prérequis pour compiler |
| --- | --- |
| Windows x64 | Rust stable avec la cible MSVC, les outils C++ de Visual Studio et le SDK Windows x64. Utilisez **Developer PowerShell for VS**. |
| macOS Apple Silicon ou Intel | Rust stable et les outils de ligne de commande Xcode. Installez-les avec `xcode-select --install` si nécessaire. |

Lancez cette commande depuis le dossier du projet.

```sh
cargo run --locked --release
```

Ouvrez [Agentic DAW](http://127.0.0.1:4765) et cliquez sur **Démo**, puis sur **Lecture**. Le serveur écoute sur la boucle locale et conserve le projet en mémoire. **Enregistrer** télécharge un fichier portable `.adaw.json` avec les WAV incorporés. **Ouvrir** permet de le reprendre.

- Ajoutez une piste instrument, puis double-cliquez sur sa ligne pour créer un clip. Déplacez le clip par glisser-déposer et modifiez sa durée dans l’inspecteur.
- Dans l’éditeur de notes, cliquez sur la grille pour ajouter une note. Sélectionnez une note pour régler sa durée ou sa vélocité. Le clic droit la supprime.
- Utilisez **Importer WAV** ou double-cliquez sur une piste audio pour placer un fichier. Le mixeur propose volume, panoramique, mute et solo.
- Utilisez la règle pour déplacer la tête de lecture, **Boucle** pour répéter l’arrangement et **Exporter WAV** pour obtenir le mix stéréo 44,1 kHz, 16 bits. Espace bascule la lecture depuis la grille. Pour annuler, utilisez Ctrl+Z sous Windows ou ⌘Z sous macOS. Ajoutez Maj pour rétablir.

Le workflow GitHub Actions **Build and test** lance les tests et compile un exécutable natif pour chaque architecture. Après une exécution réussie, téléchargez l’artefact de votre plateforme. Sous Windows, extrayez le ZIP et lancez `.\agentic-daw.exe` dans PowerShell. Sous macOS, extrayez le ZIP puis lancez les commandes suivantes dans Terminal.

```sh
tar -xzf agentic-daw.tar.gz
./agentic-daw
```

## Connecter un agent MCP

Le serveur MCP Streamable HTTP est disponible sur `http://127.0.0.1:4765/mcp`. Pour Codex, dans une autre console :

```sh
codex mcp add agentic-daw --url http://127.0.0.1:4765/mcp
codex mcp list
```

Gardez le moteur ouvert lorsque vous connectez le client. Le serveur négocie le protocole à handshake (2025-11-25, 2025-06-18 ou 2025-03-26) et répond directement en JSON. Exemple de demande à l’agent :

> Lis le projet avec get_project. Crée une piste triangle et ajoute un clip de quatre temps avec un arpège en la mineur. Puis lance la lecture.

`get_project` retourne la révision, les identifiants, les notes et les réglages. Les positions MCP commencent à zéro et sont exprimées en temps. Les hauteurs des notes suivent la numérotation MIDI, où 60 vaut Do4. `set_notes` accepte `expected_revision` pour détecter les modifications concurrentes. `transport` modifie la position et l’état de lecture demandés. Cliquez une première fois sur **Lecture** dans le navigateur pour autoriser le son. `save_project` et `export_wav` retournent l’URL locale de téléchargement de la révision sélectionnée.

## Périmètre du MVP

L’arrangement utilise une signature fixe à 4/4 et un tempo global de 40 à 240 BPM. Les instruments intégrés produisent des sons sinus, triangle ou carré. Les WAV mono ou stéréo acceptent le PCM 16, 24 ou 32 bits et le flottant 32 bits. Le projet peut durer jusqu’à trois minutes et contenir 32 pistes. Le moteur prépare un mix à chaque révision nécessaire à la lecture. La prise micro, les plug-ins VST, les périphériques MIDI, l’automation et l’étirement temporel restent hors du MVP.
