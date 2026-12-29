# assets

Game assets are not in this repo. `beta173_launcher` puts them in `assets/` in the game data folder, or in `B173_ASSETS`. It uses the first source that works:

1. Your own b1.7.3 client jar: `--client-jar <path>`, `B173_CLIENT_JAR`, or the one in the official launcher's `.minecraft/versions/b1.7.3/`.
2. The official Mojang download, with every sha1 checked.

You can also copy the b1.7.3 `assets` folder from mcasset.cloud there by hand.

Sounds were never in the jar. The launcher downloads them from Mojang's `pre-1.6` asset index into `resources/`. Set `B173_SOUNDS_DIR` to copy them from a local folder with `sound/`, `newsound/`, `music/`, `newmusic/` and `streaming/` instead.
