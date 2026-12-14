# What turning the camera cost us

**VIVI o7 1.3.0 · baseline 556 · December 13, 2026**

On the same stationary test, looking in one direction gave us 24.78 real FPS. Looking in another gave us 18.97. No movement input. Apparently sightseeing has a cover charge.

## What we ran

- Ryzen 9 5900HX, 32 GB RAM, GeForce RTX 3070 Laptop GPU, 8 GB VRAM. Windows 11 build 26300. NVIDIA 621.47 (32.0.16.2147).
- Series S, borderless 1920 × 1080, DLSS Performance preset K at 960 × 544 internal, hardware RT with fast trace, ultra directional shadows, 60 FPS ceiling, crowd and traffic at 75%, dialogue gain +8 dB. No frame generation. Warm cache.
- 3,977 MiB streaming pool and an existing 1,024 MiB NVIDIA shader heap profile. Setup leaves driver profiles alone. The launcher starts with the measured streaming pool on a detected RTX 3070 Laptop GPU and Auto elsewhere. You can change it in Graphics.
- Same runtime binary for the control and treatments. The benchmark used a separate test harness, private copies of one save and extra GPU timing. The public launcher uses ordinary per-player startup and local session logs. It skips the lab hardware sampler, scripted input and timed exits.

## Ten scripted trials

Each configuration got two 80-second trials. Each trial yielded 15 full windows of about five seconds. Real FPS counts rendered frames over elapsed time. Busy windows averaged at least 3,000 draws per frame. Dense windows averaged at least 6,500. The worst frame is the slowest single reported frame in the sample.

| Enabled features | Real FPS | Busy FPS | Dense FPS | Preparation | Median window p95 | Worst frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Control | 20.13 | 19.60 | 17.60 | 6.64 ms | 62.55 ms | 146.9 ms |
| Direct constants, FP16 and RT index reuse | 19.24 | 19.24 | 17.46 | 8.89 ms | 62.25 ms | 90.0 ms |
| RT index reuse | 19.14 | 19.14 | 16.50 | 6.36 ms | 62.85 ms | 77.2 ms |
| Native FP16 | 20.05 | 20.05 | 17.83 | 6.58 ms | 60.80 ms | 79.6 ms |
| Native FP16 and RT index reuse | **20.79** | **20.28** | **18.17** | **6.46 ms** | **59.55 ms** | **167.3 ms** |

The selected pair gained 0.66 real FPS overall and 0.57 in dense windows. It also hit a worse single hitch. Its two trial averages were 20.54 and 21.04 against 20.82 and 19.44 for the control. That spread makes the size of the improvement uncertain. The GPU averaged 1,465 versus 1,467 MHz across those pairs, with considerable variation inside individual runs.

**What shipped** — the runtime can use native half precision on supported devices and reuse validated indices during ray-tracing updates. Direct constants stay off. Enabling all three raised measured preparation time and lost frames on this route. Reuse alone also lost frames. This is why we keep a control even when a patch sounds brilliant at two in the morning.

## The manual session

The owner closed 556 normally with exit code zero. We excluded startup, the first three windows from the first 2,000-draw sample and windows below the busy threshold. The remaining 99 windows contained 10,147 frames over 508.313 seconds, or **19.96 real FPS**. The 25 dense windows contained 2,215 frames over 129.305 seconds, or **17.13 FPS**.

- 21 of 99 busy windows contained at least one frame of 100 ms or longer. The worst frame was 153.3 ms. This counts affected windows. Multiple hitches can occur within one window.
- First 30 busy windows averaged 21.78 FPS. The other 69 averaged 19.18. Scene mix changed, so this alone cannot establish a time-dependent slowdown.
- Peak sampled device memory was 7,474 MiB. The process peaked at 20,436 MiB of sampled private memory. Device use includes other applications. Private memory measures committed space. Neither peak demonstrates a leak.

## Two additional camera tests

We held still, turned right twice, then turned back in both trials. The same direction cost frames both times.

| View | Real FPS | Draws per frame | Graphics | Grouped draws | Texture upload | RT build |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| After the second turn | 18.97 | 7,889 | 46.56 ms | 22.52 ms | 0.94 ms | 0.60 ms |
| After returning | 24.78 | 4,010 | 34.23 ms | 11.99 ms | 0.96 ms | 0.60 ms |

The denser view added 12.33 ms of graphics time. Grouped draws accounted for 10.53 ms of the difference. These timings overlap. Upload and RT build timings barely moved. GPU clocks also differed. The timed draw sample covered about 6.4% of grouped draw time. Mesh draws accounted for 86% of that sample including pixel shading. This cannot isolate foliage, shadows or any single type of geometry.

A 30 FPS frame has 33.33 ms for everything. The dense view spent 46.56 ms on graphics alone. The next experiment is to label more of those draws and compare the expensive passes while preserving the picture. Selective mesh fallback remains untested.

## Checks and history

The runtime workspace reported 1,767 tests passed and 82 ignored. Separate hardware checks covered 80 FP16 values and 146 counted pipelines. Desktop tests covered 341 layout checks across nine pages and six window sizes, 19 setup checks, two sequential synthetic sessions on one profile, and isolated shader preparation. A stand-in executable tested setup and restart behavior. Gameplay measurements came from the runtime on the test laptop. A fresh Windows install and other GPUs still need independent testing.

[Machine-readable measurements](benchmark.json) · [Earlier 533 findings](findings/533-FINDINGS.md) · [534 follow-up](findings/534.md) · [Attribution](CREDITS.md)
