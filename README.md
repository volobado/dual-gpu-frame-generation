<p align="center"><img src="assets/icon.png" width="128" alt="DualGPU icon"></p>

# DualGPU: frame generation on your second graphics card

For the lucky ones with two graphics cards in one PC, like my two RTX 3060s.

In most games the second card just sits there. SLI is gone, and the RTX 3060 never had it. DualGPU gives that card a job: **one card renders the game, the other one generates extra frames in between and shows the result.** No bridge, no driver hacks, nothing injected into the game.

![Compare mode: original on the left, generated on the right](docs/compare.png)

## What you get

Measured on my PC: two RTX 3060 12 GB (one on PCIe 4.0 x16, one on x4), 2560x1440, 75 Hz monitor, the built-in 3D test scene.

| Setup | Game FPS | On screen | Slowest frame gaps (p99) |
|---|---:|---:|---:|
| One card, no generation | 41 | 41 | not measured |
| One card renders and generates | 36 | 75 | 27 ms |
| **Two cards** | **43** | **75** | **14 ms** |

Generating on the same card costs the game about 12% of its FPS. With the second card the game loses next to nothing and frame pacing stays even.

**What it is not:** real SLI. Your game does not run faster and video memory does not add up. Motion looks smoother, at the price of roughly 25-30 ms of extra latency.

## Status

Early version. So far it is tested only on my own machine with the built-in scene, **not yet in a range of real games**. If you try it, please open an issue and tell me the cards, the game and what you saw.

## Install

1. Download `DualGPU.exe` from [Releases](https://github.com/volobado/dual-gpu-frame-generation/releases). It is a single file, no installer.
2. Run it. The file is not signed, so SmartScreen may warn you.

You need 64-bit Windows 11 (Windows 10 should work, untested) and DirectX 11 cards. Different brands should work together, but I could only test NVIDIA + NVIDIA.

## Use it in a game

1. Set the game to **borderless windowed** mode.
2. Select the game window in DualGPU.
3. In section 3 pick the card **without** the monitor, click **Pin** and restart the game. Once per game.
4. Press **Ctrl+Alt+G** in the game to turn it on or off.

To see the difference first, click **Start test scene**, then **TURN ON**, and tick **Compare**.

<img src="docs/panel.png" width="420" alt="DualGPU control panel">

## Features

- Frame generation up to your monitor's refresh rate from any base FPS
- Before/after split view (**Ctrl+Alt+B**)
- Upscaling of a smaller game window to full screen
- Pin a game to a specific card (the same Windows setting as in Settings > Display > Graphics)
- Lives in the tray, can start with Windows, remembers settings and the last game, and can turn on by itself when that game is full screen

## Limits

- **Do not use it in online games with anti-cheat.** An overlay may be taken for a cheat.
- SDR only. Turn HDR off.
- Exclusive fullscreen does not work, use borderless.
- If the game already reaches your refresh rate, there is nothing to add.
- Fast motion around object edges can show artifacts.
- Windows cannot tell two *identical* cards apart when pinning. Check in Task Manager which card the game uses. If it stays on the card with the monitor, choose the other card under "Generate on".

## How it works

Windows Graphics Capture reads the game window on the generating card. Compute shaders search for motion between two frames over a 4-level luma pyramid, then build the picture for the exact moment of the next monitor refresh. A click-through overlay shows it right above the game. Written in Rust and HLSL.

## Build

```
cargo build --release
```

Useful checks: `--list` (cards), `--quality` (generated vs. real frames), `--bench <game gpu> <generation gpu|none> <load> <FPS cap> <seconds>`.

## License

MIT
