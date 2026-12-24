# Building

Windows 10 or 11, 64-bit. You need Rust (the engine pins its version in `engine/rust-toolchain.toml`), the Visual Studio C++ build tools and a Windows SDK with `dxc.exe`.

## Engine

```powershell
cd engine
.\tools\fetch-ffx.ps1
cargo build --locked --release -p larp
```

The result is `target\release\vodka.exe`, with the compiled replacement shaders in `target\shader-replace`. `LARP_FFX_DIR` points the build at a FidelityFX SDK v2.4.0 folder elsewhere.

Tests:

```powershell
cargo test --locked -p larp-gpu --lib
cargo test --locked -p larp-hle --lib
cargo test --locked -p larp-shader --lib
```

`globals_are_registered` and `literal_switches_are_classified` in `cargo test -p larp-shader --test key`, `legacy_cache_and_ambient_contract` in `larp-gpu` and, on Radeon, `ray_valid_clamps_negative_tmin_and_rejects_nan_or_negative_tmax_on_gpu` in `larp-shader` are known to fail.

## Launcher

```powershell
cd launcher
cargo test
cargo build --release
```

The result is `target\release\fortuna.exe`. Put it beside `vodka.exe`. To make one file that carries the engine, the shaders and the runtimes:

```powershell
.\fortuna.exe --root <game folder> --make-full <new.exe>
```

After a change to the engine's options, run `python tools/catalog.py ../engine`.

## Reports and updates

`launcher/assets/serwer.txt` is empty here, so reports and updates are off. The server behind them is not part of this repository.

`launcher/assets/wydania.txt` is the public half of the key that signs official updates. Put your own there if you publish your own builds. Never commit the private half.
