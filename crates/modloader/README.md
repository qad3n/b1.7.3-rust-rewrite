# Mod loader

Built into the game, nothing to install. Without mods the game runs as vanilla.

To make a mod, see the [modding SDK](https://github.com/qad3n/b1.7.3-modding-sdk).

## Playing with mods

Put `.bmod` files in `mods/` in the game data folder, or `server/mods/` for a server, and start the game. The server and its players need the same content mods. The join screen names any that are missing or have the wrong version.

The Mods and Texture Packs screen has a "Mods" button that lists your mods with their settings, load problems and keybind conflicts. F3 shows how much tick time each mod uses.

If a mod crashes or hangs, the loader turns it off and the game keeps running.

Removing a mod is safe. Its blocks and items become placeholders, and the loader backs up the world once first.

## Settings

`config/<modid>.toml` holds a mod's settings. `config/loader.toml` sets what happens when a mod is too slow:

```toml
[watchdog]
action = "warn"        # warn | disable | stop
tick_budget_ms = 20.0  # time a mod may use per tick
strikes = 40           # slow ticks in a row before the action
```

In `server.properties`:

- `modsloaded=false` ignores `mods/` and keeps the server vanilla.
- `strictmods=true` refuses any client whose mod list differs. By default only missing or mismatched mods that the client needs are refused.

Logs are `logs/client.log` and `logs/server.log`. Mod lines start with the mod id, such as `[ruby]`.

## How it works

- A `.bmod` is a zip with a `mod.toml`, optional `data/` and `assets/`, and an optional `mod.wasm` that runs in a sandbox.
- Blocks and items have names like `ruby:ruby_ore`. The loader picks the numeric ids and stores them per world, and chunks and item stacks save names. Adding or removing mods doesn't scramble a save.
- Each mod's data on entities, tiles, chunks, stacks and the world has its own slot, so mods can't overwrite each other.
- Changes to blocks and spawns a mod doesn't own run last, in load order. Clashes show in the Mod Loader screen under "Block changes".
- Two mods can want the same command. The first in load order gets the short name, and `/<modid>:<name>` always works.

## When a client needs a mod

A `side = "both"` mod is needed when it adds blocks, items, entities, tile entities, dimensions or biomes. A mod with network channels is needed too, unless it sets `[network] required = false`. Mods for one side only are never needed.

## Changing the loader

The game calls the loader at the hook sites in `hooks.toml`. A released hook or API contract never changes, new behavior gets a new version. `mod_protocol`, the SDK and the examples are in the `vendor/b1.7.3-modding-sdk` submodule: push a change there first, then commit the submodule bump here.
