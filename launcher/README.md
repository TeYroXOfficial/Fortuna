# Fortuna

Launcher for our AMD / NoMesh build of the vodka compat layer. One exe, put
beside `vodka.exe`; it needs no installation.

- `Graj`: start and stop the game, play time, last log
- `Obraz`, `Wydajność`, `Sterowanie`: the layer's settings with presets
- `Zaawansowane`: every option of `settings.ini`, with search
- `Save'y`: copies saves from other launchers on the PC; the old ones are kept in
  `save-backups` beside them and can be restored
- `Mody`: puts in mods and trainers (`.asi`, `.dll`, archive, folder), turns them
  on and off; off and replaced ones lie in `mods-off`
- `System`: what the PC has and where things are

It writes `settings.ini` and `bindings.ini` of the game's data folder (comments
are kept) and its own `fortuna.json`. It only reads the PowerShell launcher's
`vodka-nomesh-config.json`, so both launchers can be used side by side.

    fortuna.exe --play          start the game at once
    fortuna.exe --root <dir>    use another game folder
    fortuna.exe --lang en       Polish (`pl`) or English (`en`)

Texts are written in both languages where they are shown: `tr("pl", "en")`.
Without a choice under `System` it is Polish on a PC whose Windows or region is
Polish, and English elsewhere.

For checks: `--shot <page> <bmp>` (with `--tab <n>`) pictures a page, `--pace
<txt>` measures how evenly the start page is drawn.

## Build

    python tools/catalog.py <vodka source tree>    # after the layer's options change
    cargo test --offline
    cargo build --offline --release

The installed `fortuna.exe` carries the engine, the reworked shaders, SDL3, D3D12
and FSR: `fortuna.exe --root <game folder> --make-full <new.exe>`. Make it again
after each new `vodka.exe`.

`Wydajność` > `Shadery` runs the layer's `prepare-shaders` with the variables of a
start and shows how far it is; mesh shaders are turned off there
(`LARP_MESH_EMULATION=1`).

No game files and no shader caches belong in this repository.
