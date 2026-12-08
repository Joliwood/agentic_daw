# Agentic DAW

Station audio native open source en Rust pour Windows et macOS, avec serveur MCP intégré. La fenêtre du DAW et le client MCP travaillent sur le même arrangement et partagent l’historique d’édition.

## Vision du projet

La composition orchestrale est la première priorité d’Agentic DAW. L’objectif est de proposer un instrument virtuel VST par instrument de l’orchestre, avec des sons de qualité adaptés à la réalisation de maquettes orchestrales (mockups). Tous ces instruments seront entièrement gratuits.

Le but est de pouvoir ouvrir un projet et commencer à composer, à la main ou via MCP, sans devoir chercher, installer et configurer séparément les VST et autres plug-ins nécessaires à chaque instrument.

## Démarrer

Le MVP cible Windows x64 et macOS sur Apple Silicon ou Intel. La fenêtre d’arrangement, le mixeur et l’éditeur de notes tournent dans l’application. Le son est envoyé au périphérique de sortie par défaut du système.

| Système | Prérequis pour compiler |
| --- | --- |
| Windows x64 | Rust stable avec la cible MSVC, les outils C++ de Visual Studio et le SDK Windows x64. Utilisez **Developer PowerShell for VS**. |
| macOS Apple Silicon ou Intel | Rust stable et les outils de ligne de commande Xcode. Installez-les avec `xcode-select --install` si nécessaire. |

Lancez cette commande depuis le dossier du projet.

```sh
cargo run --locked --release
```

Dans la fenêtre **Agentic DAW**, cliquez sur **Demo**, puis sur **Play**. **Save** crée un fichier portable `.adaw.json` avec les WAV incorporés. **Open…** permet de le reprendre.

- Ajoutez une piste instrument, puis double-cliquez sur sa ligne pour créer un clip. Déplacez le clip par glisser-déposer et modifiez sa durée dans l’inspecteur.
- Dans l’éditeur de notes, cliquez sur la grille pour ajouter une note. Sélectionnez une note pour régler sa durée ou sa vélocité. Le clic droit la supprime.
- Utilisez **Import WAV…** ou double-cliquez sur une piste audio pour placer un fichier. Le mixeur propose volume, panoramique, mute et solo.
- Utilisez la règle pour déplacer la tête de lecture, **Loop** pour répéter l’arrangement et **Export WAV…** pour obtenir le mix stéréo 44,1 kHz, 16 bits. Espace bascule la lecture depuis la grille. Pour annuler, utilisez Ctrl+Z sous Windows ou ⌘Z sous macOS. Ajoutez Maj pour rétablir.

Le workflow GitHub Actions **Build and test** lance les tests et compile un exécutable natif pour chaque architecture. Après une exécution réussie, téléchargez l’artefact de votre plateforme. Sous Windows, extrayez le ZIP et ouvrez `agentic-daw.exe`. Sous macOS, extrayez le ZIP puis lancez les commandes suivantes dans Terminal.

```sh
tar -xzf agentic-daw.tar.gz
open "Agentic DAW.app"
```

## Connecter un agent MCP

Le serveur MCP Streamable HTTP est disponible par défaut sur `http://127.0.0.1:4765/mcp`. Si le port est occupé, utilisez l’adresse affichée en bas de la fenêtre. Pour Codex, dans une autre console :

```sh
codex mcp add agentic-daw --url http://127.0.0.1:4765/mcp
codex mcp list
```

Gardez le moteur ouvert lorsque vous connectez le client. Le serveur négocie le protocole à handshake (2025-11-25, 2025-06-18 ou 2025-03-26) et répond directement en JSON. Exemple de demande à l’agent :

> Lis le projet avec get_project. Crée une piste triangle et ajoute un clip de quatre temps avec un arpège en la mineur. Puis lance la lecture.

`get_project` retourne la révision, les identifiants, les notes et les réglages. Les positions MCP commencent à zéro et sont exprimées en temps. Les hauteurs des notes suivent la numérotation MIDI, où 60 vaut Do4. `set_notes` accepte `expected_revision` pour détecter les modifications concurrentes. `transport` pilote la lecture de l’application native. `save_project` et `export_wav` retournent l’URL locale de téléchargement de la révision sélectionnée.

## Périmètre du MVP

L’arrangement utilise une signature fixe à 4/4 et un tempo global de 40 à 240 BPM. Les instruments intégrés produisent des sons sinus, triangle ou carré. Les WAV mono ou stéréo acceptent le PCM 16, 24 ou 32 bits et le flottant 32 bits. Le projet peut durer jusqu’à trois minutes et contenir 32 pistes. Le moteur prépare un mix à chaque révision nécessaire à la lecture. La prise micro, les plug-ins VST, les périphériques MIDI, l’automation et l’étirement temporel restent hors du MVP.
