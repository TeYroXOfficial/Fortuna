# Fortuna

[Polski](README.pl.md)

A build of the Xbox Series compatibility layer for Windows, tuned for AMD Radeon, with its own launcher.

![The launcher](docs/launcher.png)

> **No game files here.** This repository has no game files, game code, assets, saves or shader caches, and Fortuna never downloads the game. You need your own copy of the Xbox Series title. The project is not connected with the game's developer or publisher.

## What it has

- **Cards without mesh shaders.** Radeon RX 5000 (RDNA1) and similar cards run through compute emulation, based on NoMesh.
- **Colours without ray tracing.** Cards that cannot trace rays get replaced indirect light, reflections and white balance, checked side by side with the ray-traced picture.
- **Anti-Lag on any card.** AMD's Anti-Lag 2 where the driver has it, the layer's own pacing elsewhere. It also works with frame generation.
- **A benchmark.** The game flies through 10 places by itself and lists the FPS of each, with the settings used. It works on a copy of your saves.
- **A launcher in one file.** Settings with presets, keyboard and mouse bindings, saves, mods, shader preparation and missing parts. In English and Polish.
- **An in-game panel.** F9 shows live charts, F10 the settings.
- **Autosave around missions.** Off by default.

## Measured

Radeon RX 7800 XT, Ryzen 9 9950X, 1920x1200, Series X mode, FSR at native resolution, no frame generation. One run of the built-in benchmark, build max31.

| Place | FPS | Worst 1% |
| --- | ---: | ---: |
| Roadworks in the north | 49.1 | 40.9 |
| Vice Beach | 48.4 | 39.3 |
| Leaf Links golf course | 47.7 | 35.4 |
| Country road | 46.6 | 35.6 |
| Grassrivers swamps | 44.6 | 35.5 |
| Beach hotels, evening | 44.3 | 32.0 |
| Downtown, day | 40.4 | 26.8 |
| Avenue north of downtown | 39.2 | 27.0 |
| Key Lento | 39.0 | 21.4 |
| Downtown, night | 38.3 | 27.2 |

The path for RX 5000 is tested mostly on the RX 7800 XT with mesh shaders and ray tracing switched off. It has been played on a real RX 5700 XT, where an earlier build once lost the card (`0x887A0006`). The cause is not known yet, so reports from real cards are welcome.

## Use it

1. Put `fortuna.exe` in a folder of its own and start it.
2. Open **Components**. It shows what is there and what is missing, and installs the missing parts.
3. Point it at your own copy of the game and press **Play**.

The first start takes longer, because the shaders are compiled. You can do that ahead under **Performance > Shaders**.

You need Windows 10 or 11 (64-bit), a CPU with AVX2 and a Direct3D 12 card. With 8 GB of video memory, start in Series S mode. The game commits about 24 GB of memory, so the Windows page file should be at least 12 GB. The launcher checks it and can set it for you.

## What is where

| Folder | What it is |
| --- | --- |
| `engine/` | The layer (`vodka.exe`), Rust and HLSL |
| `launcher/` | The launcher (`fortuna.exe`), Rust and egui |

[BUILDING.md](BUILDING.md) says how to build them.

## Privacy

The launcher sends nothing unless you agree to it. With your consent it sends play time, FPS, settings, the PC's hardware and, after a crash, the log. Built from this source it has no server address, so it sends nothing at all until you put one in.

## Reporting a problem

Add your card, driver version, the build from the launcher's bottom left corner, and the newest file from the `logs` folder. Please do not attach game files, shader caches or saves.

## Credits

Fortuna stands on the work of others. The full list is in [CREDITS.md](CREDITS.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). Parts under other licenses keep their own notices beside them.
