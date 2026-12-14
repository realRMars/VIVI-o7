# VIVI o7

**[Download stable 1.3.0 for Windows x64](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.0/VIVI-o7-Setup.exe)** · [Release and checksums](https://github.com/realRMars/VIVI-o7/releases/tag/v1.3.0) · [Setup guide](INSTALL.md) · [Benchmarks](FINDINGS.md) · [Report a run](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md)

**[Try the 560 preview](https://github.com/realRMars/VIVI-o7/releases/tag/v1.3.1-preview.1)** · [Preview setup](https://github.com/realRMars/VIVI-o7/blob/v1.3.1-preview.1/INSTALL.md) · [560 play report](https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md&title=%5BPlay%20report%5D%20560%20preview%20-%20) · [Community reports](https://vi.hails.app/port/realrmars-vivi-o7/)

The preview installs alongside stable with its own profile and shader cache. It keeps the renderer we drove in 559 and adds thermal lights to the detailed F9 counter. [Read the 559 results and test limits](https://github.com/realRMars/VIVI-o7/blob/v1.3.1-preview.1/FINDINGS.md).

**Got ten minutes?** Try a busy street on foot and behind the wheel. Tell us whether it loaded, how it ran and if you could save and reload. A clean run helps too. [Check existing reports](https://github.com/realRMars/VIVI-o7/issues) or use the play report above. Include your hardware, settings, real FPS and time played. Keep personal paths, raw logs and saves private.

Our laptop passed the benchmark standing still. Then we turned the camera. Apparently the expensive peripheral was the right stick.

VIVI o7 is a Windows compatibility runtime and launcher built on LarpCity. We’re chasing smoother real frames on laptops with limited graphics memory. **Version 1.3.0 is based on test 556.** It includes the runtime, a setup wizard, a lime FPS counter, live controls and an end-of-session graph. The big number is real FPS. Generated frames get their own explanation.

## Start here

1. Download **VIVI-o7-Setup.exe**. Check its SHA-256 against the [release checksums](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.0/SHA256SUMS.txt). The installer has no Windows publisher certificate. The update manifest has a separate signature.
2. Use a current Windows x64 PC with .NET Framework 4.8, PowerShell 7.2+ x64 and a modern DX12 GPU supporting enhanced barriers, hardware ray tracing and mesh shaders. Setup checks prerequisites and offers Microsoft installers.
3. Let Setup fetch and verify the pinned support package, or point it at the matching LarpCity v1.3.1 Windows FULL archive or its bin folder. **Bring your own complete, compatible files.** Choose the x64 executable beside `MicrosoftGame.config`. Keep the whole folder together. No commercial content is supplied.
4. Open **VIVI o7**. Confirm **Your system**, press **Apply**, then **Play**. First compilation can take a while. The cache usually makes the next start faster. When you close the session, the launcher comes back with your results and **Play Again**.

You can import saves, prepare shaders, change the position of the counter and opt into stable updates. Your profile and logs stay local. The updater ZIP is for VIVI. The source ZIP is for developers. The installer is for people who have already met enough ZIP files today.

## Why we Frankenstein ports

One fork did a good job keeping the GPU fed. Another showed a better way to bind render targets. A third had a counter we could actually read. Switching between whole builds changed too many things at once, so we brought individual ideas into one runtime, tested them on the same laptop and kept a record of the misses.

| Where we looked | What we learned |
| --- | --- |
| LarpCity, CNF, VIctory and Darner | The translation layer, device support, graphics and audio work gave us a starting point. |
| VODKA and Gimzzy | A compact counter, descriptor reuse, submission scheduling and a preference for faster ray traversal were worth investigating. |
| BandAid | Its render-target handling gave us a useful comparison when repeated binding was expensive. |
| cs2.c | Reusing temporary storage and checking optimized output against a reference transferred well. Its FPS figures stayed home. |
| VIVI | We added upload batching, timing and stall analysis, a per-player launcher, save import, shader preparation, local reports and a verified update path. |

[Credits, source links and inherited notices](CREDITS.md) explain which projects supplied code and which informed the experiments. The owner tested by hand and called out regressions. OpenAI Codex (GPT-6) assisted with implementation, scripted tests, packaging and analysis.

## Meet the potato

A Ryzen 9 5900HX, 32 GB RAM and an RTX 3070 Laptop GPU with 8 GB VRAM are doing the work. The chassis also doubles as a very small, very loud weather station.

| Test | Real FPS | Dense scenes | Worst frame |
| --- | ---: | ---: | ---: |
| Scripted control, two trials | 20.13 | 17.60 | 146.9 ms |
| Native FP16 and RT index reuse, two trials | 20.79 | 18.17 | 167.3 ms |
| Manual 556, busy gameplay | 19.96 | 17.13 | 153.3 ms |

All three used DLSS Performance with RT on and frame generation off. **We haven’t reached 30 real FPS.** The scripted pair raised the average by 0.66 FPS and still produced the worst individual frame. The longer manual session covered different scenes. [See the measurements, settings and limitations](FINDINGS.md).

You’re most likely to find this useful if you have a similar 8 GB laptop GPU, want to understand why motion feels uneven, or like comparing settings without guessing which session you just played. Other GPUs are welcome. We have measurements from one machine. If a view turns your FPS into a slideshow, tell us what changed in the frame count, camera direction and memory pressure. A repeatable slowdown beats an especially flattering screenshot.

## Project

[How to build](BUILD.md) · [Runtime source changes](source/) · [Desktop source](desktop/) · [GPL-3.0-or-later](LICENSE) · [Buy the potato a coffee](https://buymeacoffee.com/realrmars)

Independent community project. Use only files you have permission to use. Please keep personal information, commercial content, raw logs, save data and third-party binaries out of issues and pull requests.
