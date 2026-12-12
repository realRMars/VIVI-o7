# VIVI o7

**Windows x64 · LarpCity performance fork · [v533 source changes](https://github.com/realRMars/VIVI-o7/releases/tag/v533) · [Results](FINDINGS.md) · [Report a run](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md)**

> **Source only.** The ZIP contains the files we changed and the measurements. It has no executable, installer, game data or vendor DLLs. Double-clicking a Rust file will, at best, open a text editor.

### What you need

| If you want to… | You’ll need |
| --- | --- |
| Read the results | [The findings](FINDINGS.md) and [the numbers](benchmark.json). No GPU required. |
| Build v533 | The full [LarpCity v1.3.1 source at `01a59134`](https://github.com/larpcity/larp/tree/01a5913403c77f5f86823079791e963f92998daf) plus the changed files in [`source/`](source/). The paths match that revision. The test build used Rust 1.98.1 for Windows x64 MSVC, Cargo, Visual Studio C++ Build Tools and the Windows SDK with `dxc.exe`. |
| Run a compiled build | 64-bit Windows, a DirectX 12 GPU and driver, the Visual C++ x64 runtime, the built executable and replacement shaders, and your own complete game files. Keep saves and settings separate from the rebuildable shader cache. |
| Match our graphics | An NVIDIA RTX GPU with hardware ray tracing and the DLSS Super Resolution runtime (`nvngx_dlss.dll`). Our setup includes the D3D12 Agility runtime. The executable can fall back to Windows D3D12. Frame generation was off. FSR, DLSS frame generation and recording software aren't required for this profile. |

We tested on an RTX 3070 Laptop. Minimum specs remain unverified. We measured **19.81 real FPS** over busy play and **17.94** in dense scenes. If you test a build, [report your run](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md) and separate rendered FPS from generated frames.

**[534 results and stall analysis](findings/534.md) · [Candidate source](https://github.com/realRMars/VIVI-o7/tree/953841c32f0b1a36f3a2efadb2368505b4548bc9)**

We crossed 20 real FPS in busy play. One frame took a personal day. Buffer-send peaks dropped from 88.42 to 19.39 ms, but dense scenes hitched more often and the worst frame lasted 1.11 seconds. **533 remains the latest release.** The 534 test found a useful target for the next fix when several workers want upload memory at once.

## We found a queue. Naturally, it had a queue.

The GPU asked for its next batch of work. The CPU was still getting the textures ready. In the grand tradition of video game development, we considered adding a loading screen. Instead, we let the buffer uploads leave early.

VIVI o7 is a Windows performance fork based on LarpCity. Our test machine has 8 GiB of VRAM. Our benchmark is a drive through a busy neighborhood. Looking at a wall remains an excellent way to win an argument on the internet.

### What changed in 533

- Buffer copies can start while the CPU prepares textures. Readbacks and dependent work still wait their turn.
- Existing storage workers can prepare small textures in spare heap space. If the room is full, the normal allocation path takes over.
- Compatible resource transitions share a batch. Copies keep their original order. No passing on the right.
- A longer descriptor history lets the renderer look up what changed during a streaming burst. If the history runs out, it still checks the whole table.

### Measured results

| Completed run | Busy real FPS | Dense real FPS | Intervals reaching 100 ms | Intervals reaching 200 ms |
| --- | ---: | ---: | ---: | ---: |
| 532 | 20.00 | 17.67 | 110 of 453 | 11 of 453 |
| 533 | 19.81 | 17.94 | 18 of 114 | 4 of 114 |

Median dense-scene time waiting for submission fell from 4.91 to 2.45 ms. Within comparable draw-count bands, real FPS barely moved. Severe hitches remain. The test sessions covered 38.75 and 9.76 minutes of busy play. Dense means at least 6,500 draws per frame. Multiple long frames can share one interval. See [the comparison](FINDINGS.md) and [aggregate measurements](benchmark.json).

### What is in the source package

This is a source-only set of changed files relative to [LarpCity v1.3.1](https://github.com/larpcity/larp/tree/01a5913403c77f5f86823079791e963f92998daf). The source directory uses upstream paths and includes changed files, license notices and the visual update. Unchanged upstream dependencies are outside the package. No local Git history, raw logs, saves, compiled programs, SDKs or game assets are distributed. The revision date is 12 December 2026.

The measured o7 revision was 75b653f5, based on 9128b80e. The HUD update came afterwards. It adds lime progress and real FPS, and reserves the top fifth of the right side for status indicators. Five isolated Rust checks passed with a substitute drawing canvas. In-game clearance and a full build of the presentation update remain unverified. The performance changes were tested together.

The 533 replay matched data, copy order and final resource states across 2,133,000 modeled copies. An independent workload went from 711,000 barrier calls to 6,600. A workload in which every copy depended on the previous one kept all 711,000. The laws of causality survived the optimization.

### Test bench

AMD Ryzen 9 5900HX, 32 GB RAM, NVIDIA GeForce RTX 3070 Laptop GPU with 8 GB VRAM, NVIDIA 621.47 (32.0.16.2147), Windows build 26300. Series S profile, 1920 × 1080 borderless, DLSS Performance preset K, hardware RT with fast trace, frame generation off, 1,024 MiB shader heap, 3,977 MiB streaming budget, 75% crowd and traffic, warm cache. Local phone gain +5 dB. The test laptop is an Alienware m15 Ryzen Edition R5. Integrated AMD Radeon driver 31.0.21925.2001. Windows 11 Home 26H2 build 26300.10075. The graphics path used the NVIDIA adapter.

### Credits

Built on [LarpCity](https://github.com/larpcity/larp) v1.3.1 and its VIctory and Darner lineage. The small performance panel follows [VODKA](https://github.com/skuza-oss/vodka). Thanks to [Kisanae](https://github.com/larpcity/larp/pull/2253), [larping-clanker](https://github.com/larpcity/larp/pull/2694), [muffincobra](https://github.com/larpcity/larp/pull/3092), [MrHumanRebel](https://github.com/larpcity/larp/pull/5698) and [s3lverd](https://github.com/larpcity/larp/pull/4910) for the upload, texture preparation and descriptor work that informed this version. [Infatoshi/cs2.c](https://github.com/Infatoshi/cs2.c) inspired the reusable batch workspace and reference checks.

The o7 work includes bounded early texture placement, ordered transition batching, indexed descriptor history and paired stall measurements. The project owner drove the laptop tests. OpenAI Codex (GPT-6) assisted with implementation, review, offline testing and analysis.

## Additional sources and inherited notices

- **LarpCity** supplies the emulator, translation layer, rendering stack and existing fixes. Local work includes adaptations of LarpCity #2673 and #5404.
- **VODKA v0.5.3 and Gimzzy** informed the submission planner and compact FPS display. VODKA changes `6ccc959`, `abd2817`, `2d1dc51` and `b766927` informed descriptor reuse and the fast-trace preference.
- **BandAid** revision `efa018ba` was the reference for the render-target binding comparison leading to `fb416e33`.
- **Local testing and engineering.** The operator supplied the hardware, drove the comparison routes and reported regressions. OpenAI Codex (GPT-6) worked on implementation, log analysis and offline verification. GPT-6 Luna assistants performed read-only checks of provenance, disk use and dependencies. The upstream credits and third-party notices remain in force.

## Credits, Contributors & License

### Upstream Foundations
- **CNF (`larp` commit `1c2a608`, `GPL-3.0-or-later`)** — original `larp` base preserved untouched on the [`stock-original`](https://github.com/larpcity/larp/tree/stock-original) branch.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors (`GPL-3.0-or-later`).
- **[Darner](https://github.com/tyr0nsur/Darner)** and contributors (`GPL-3.0-or-later`) for DualSense HID, button prompts, `nv-profile`, HDR10, exposure, AMD `amdxc64` fixes, phone audio, direct mouse camera, and Z-ROX controller hold.
- **[XCL](https://github.com/ivall/xcl)** by ivall and contributors (`GPL-2.0-only`) as behavioral reference.

### Community Contributors & Maintainers
Huge thanks to everyone whose PRs, debugging, DRED/RGD captures, and hardware testing made LarpCity possible:
- **Core Reviewers, GPU, Shaders, Memory & Stability:** `@vanya890`, `@ZerefDragnee1l`, `@Kal0s-design`, `@weidana678-star`, `@snakeed`, `@erdtreefaithful`, `@yyc160`, `@kadiratesdev`, `@ambrosia-works`, `@Lakanya`, `@smacket-dev`, `@prikhi`, `@SteamEngineAmur`, `@ExzoTikStyle`, `@unluckiestly`, `@mikakod`, `@az1111mb`, `@HolyRoses`, `@DriifterSelf`, `@Logan1h`, `@iws322112`, `@rtho782`, `@kirksw`, `@talfour`, `@Sans0001010`, `@owsware`, `@Bud-Open`, **Mitto** (`drawn-pipelines.txt` hot-PSO residency design).
- **AMD RDNA Debugging, Live-Quads Breakthrough & Community Forks:** `@Dyll-Dot`, `@Skilletz-ttv`, `@Spo7ty`, `@iceboerg00` (`larp-amd`), `@Bov3rs` (`larp-amd`), `@Zelbrad` (`VIda-LARP`), `@StormicK` (`larp-amd-linux`), `@MrStuffnStuff` ([`MrStuffnStuff/larp-amd-linux`](https://github.com/MrStuffnStuff/larp-amd-linux)).
- **Linux / SteamOS / Proton:** `@cadae`, `@r32601366`.
- **Controls, Input, Ultrawide, UI & Localisation:** `@greedtv92`, `@IndianStalker`, `@Kassadd`, `@860776819`, `@Logard0`, `@Lynat1k`, `@Wraithstalker90`, `@H-Bole`, `@Magn-coder`, `@SheppardX`, `@Omnicrash`, `@compl3xity1337`.
- **Fluxer Community Moderators:** **Xinsys** (`Xinsys#6772`) and **NotPecunia** (`9soqko#7988`).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).
