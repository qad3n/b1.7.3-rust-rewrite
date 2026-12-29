# beta173_launcher

Offline command line launcher for the client. It installs the game assets and starts the game.

```
beta173_launcher [--client-jar <path>] [--game <path>] [--dev]
```

- `--client-jar` takes the assets from your own b1.7.3 jar, see [assets/README.md](../../assets/README.md).
- `--game` starts another `beta173` binary than the one next to the launcher.
- `--dev` keeps the game in this console until it exits. Without it the launcher exits and the game logs to `logs/client.log`.

The game asks for a player name the first time you open Multiplayer. To set it by hand, run `beta173 <name> <session>`.
