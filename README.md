# VIVI o7

**Windows x64 · VIVI performance archive · [v533 source changes](https://github.com/realRMars/VIVI-o7/releases/tag/v533) · [Results](FINDINGS.md) · [Report a run](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md)**

> **Source only.** The ZIP contains the files we changed and the measurements. It has no executable, installer, game data or vendor DLLs. Double-clicking a Rust file will, at best, open a text editor.

## 534 candidate · The paperwork got faster. The traffic filed a complaint.

**[534 drive results](https://github.com/realRMars/VIVI-o7/blob/main/findings/534.md)** · Busy FPS rose from 19.81 to 20.34, but dense scenes hitched more often. The earlier source release is [v533](https://github.com/realRMars/VIVI-o7/releases/tag/v533). This branch contains the 534 source changes against the [external v1.3.1 revision](SOURCE.json). The linked v533 download and the comparison data below are for the earlier build.

### Where we looked

Three long-frame intervals in 533 had buffer-send peaks between 48 and 88 ms. A fourth included a 152 ms texture staging allocation. The peaks can come from different frames in the same interval. In 534 the longest buffer-send spike fell to 19.39 ms. Texture stalls remain.

- A full fed-heap drain now updates each staging arena once. Partial drains still account for each piece. Uploads and readbacks keep their order and reuse the original list allocation where possible.
- Mip workers can share a texture allocation in progress. A worker asks to wait up to 4 ms, then checks for room again. The submission path and late readers can continue independently. Even the driver has to take a number.
- The existing interval report splits buffer collection, lock waits, planning, recording, queue calls, signalling, cleanup, readbacks and sparse mappings. It pairs time, copy count and KiB from the same slow upload. The lime HUD is included.

### What we verified

1,630 workspace tests passed, 69 were ignored in that pass, and 12 hardware cases passed separately on the RTX 3070 Laptop. The first mesh check lacked its synthetic input path. It passed after the fixture directory was supplied. A separate RT flag check passed too.

The old and new accounting paths agreed across 4,096 synthetic batches representing 7,717,865 cuts. For 11,758 one-cut entries across six active arenas in 48 slots, the median CPU time for accounting alone went from 15.3 microseconds to about 0.1 microseconds over 400 paired samples. The smaller number is near the timer’s resolution. **About 0.015 ms saved here cannot explain a 48 ms hitch.** This tests bookkeeping alone. See the drive results above for real FPS, memory and hitches. Audio quality was not measured.

---

### What you need

| If you want to… | You’ll need |
| --- | --- |
| Read the results | [The findings](FINDINGS.md) and [the numbers](benchmark.json). No GPU required. |
| Build this candidate | The full [external v1.3.1 source at 01a59134](SOURCE.json) plus the changed files in [`source/`](source/). The paths match that revision. The test build used Rust 1.98.1 for Windows x64 MSVC, Cargo, Visual Studio C++ Build Tools and the Windows SDK with `dxc.exe`. |
| Run a compiled build | 64-bit Windows, a DirectX 12 GPU and driver, the Visual C++ x64 runtime, the built executable and replacement shaders, and your own complete game files. Keep saves and settings separate from the rebuildable shader cache. |
| Match our graphics | An NVIDIA RTX GPU with hardware ray tracing and the DLSS Super Resolution runtime (`nvngx_dlss.dll`). Our setup includes the D3D12 Agility runtime. The executable can fall back to Windows D3D12. Frame generation was off. FSR, DLSS frame generation and recording software aren't required for this profile. |

We tested on an RTX 3070 Laptop. Minimum specs remain unverified. We measured **19.81 real FPS** over busy play and **17.94** in dense scenes. If you test a build, [report your run](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md) and separate rendered FPS from generated frames.

## We found a queue. Naturally, it had a queue.

The GPU asked for its next batch of work. The CPU was still getting the textures ready. In the grand tradition of video game development, we considered adding a loading screen. Instead, we let the buffer uploads leave early.

VIVI o7 is a Windows compatibility runtime. Our test machine has 8 GiB of VRAM. Our benchmark is a drive through a busy neighborhood. Looking at a wall remains an excellent way to win an argument on the internet.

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

### What was in the v533 package

The v533 release was a source-only set of changed files relative to [external v1.3.1 source at 01a59134](SOURCE.json). The v533 source directory uses upstream paths and includes changed files, license notices and the visual update. Unchanged upstream dependencies are outside the package. No local Git history, raw logs, saves, compiled programs, SDKs or game assets are distributed. The revision date is 12 December 2026.

The measured o7 revision was 75b653f5, based on 9128b80e. The HUD update came afterwards. It adds lime progress and real FPS, and reserves the top fifth of the right side for status indicators. Five isolated Rust checks passed with a substitute drawing canvas. The 534 candidate builds with the HUD. In-game clearance remains unverified. The performance changes were tested together.

The 533 replay matched data, copy order and final resource states across 2,133,000 modeled copies. An independent workload went from 711,000 barrier calls to 6,600. A workload in which every copy depended on the previous one kept all 711,000. The laws of causality survived the optimization.

### Test bench

AMD Ryzen 9 5900HX, 32 GB RAM, NVIDIA GeForce RTX 3070 Laptop GPU with 8 GB VRAM, NVIDIA 621.47 (32.0.16.2147), Windows build 26300. Series S profile, 1920 × 1080 borderless, DLSS Performance preset K, hardware RT with fast trace, frame generation off, 1,024 MiB shader heap, 3,977 MiB streaming budget, 75% crowd and traffic, warm cache. Local phone gain +5 dB. The test laptop is an Alienware m15 Ryzen Edition R5. Integrated AMD Radeon driver 31.0.21925.2001. Windows 11 Home 26H2 build 26300.10075. The graphics path used the NVIDIA adapter.

[Source history and license notices](CREDITS.md)
