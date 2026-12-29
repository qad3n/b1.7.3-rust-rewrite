# b1.7.3-rust-rewrite

Minecraft Beta 1.7.3 client and server in Rust. It started as a 1:1 port, preserves the game and its quirkiness in its entirety, and adds a built-in [mod loader](crates/modloader/README.md).

This is a hobby project and a proof of concept.

## Build and run

```
git clone --recurse-submodules https://github.com/qad3n/b1.7.3-rust-rewrite.git
cd b1.7.3-rust-rewrite
./run.sh
```

`run.sh` builds and starts the client, `run_server.sh` the server. On Windows use the `.bat` files. The launcher downloads the game assets from Mojang on first start, see [assets/README.md](assets/README.md) for using your own jar.

`cargo build --release` puts `beta173_launcher`, `beta173` and `beta173_server` in `target/release`.

## Game data

Saves, mods, config, logs and options are in one folder. The server's files are in `server/` inside it.

- Linux: `~/.local/share/beta173`
- Windows: `%APPDATA%\beta173`
- macOS: `~/Library/Application Support/beta173`

Set `B173_HOME` to use another folder.

## Mods

Drop a `.bmod` file into `mods/`. One file works on the client and the server.

- [b1.7.3-rust-mods](https://github.com/qad3n/b1.7.3-rust-mods): ported mods
- [b1.7.3-modding-sdk](https://github.com/qad3n/b1.7.3-modding-sdk): make your own
- [b1.7.3-modport](https://github.com/qad3n/b1.7.3-modport): port a Java mod

## Source layout

```
crates/
  game/         shared by the client and server
  client/       beta173
  server/       beta173_server
  launcher/     beta173_launcher
  modloader/    mod loader
  auth/         server accounts and encryption
  common/       NBT, noise, chunk coordinates
  jvm/ lwjgl/ awt/   stand-ins for the Java pieces the game used
vendor/         pudscode (sound) and the modding SDK, both submodules
```

## License

Free for non-commercial use, see [LICENSE](LICENSE). Minecraft belongs to Mojang and Microsoft. This project is not affiliated with them.
