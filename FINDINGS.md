# Why I kept 559 for the 560 preview

We got fewer long pauses on the second drive. We also got the single longest pause of either drive. Both show up in the table because an average would hide the part that made me look down at the keyboard.

| Real gameplay, frame generation off | 558 | 559 |
|---|---:|---:|
| Time included | 648.6 s | 404.4 s |
| Real FPS | 17.33 | 21.97 |
| Dense scene FPS | 16.12 | 20.02 |
| Median CPU preparation per frame across windows | 13.40 ms | 10.00 ms |
| Median of window p95 frame times | 77.85 ms | 56.30 ms |
| Windows with a frame ≥100 ms | 80/124 (64.5%) | 22/79 (27.8%) |
| Windows with a frame ≥200 ms | 58/124 | 10/79 |
| Worst frame | 592 ms | 804 ms |
| Peak reported VRAM | 6,752 MiB | 6,623 MiB |

For each drive we found the first sampling window averaging at least 2,000 draws per frame, skipped three windows starting there, then kept windows averaging at least 2,000 draws. Dense windows averaged at least 6,500 draws (40 windows in 558 and 19 in 559). FPS is the sum of frames divided by elapsed time in the included windows. The launcher's busy gameplay card uses a separate filter. Each window counts once per hitch threshold even if several frames crossed it.

The drives had different routes or scene mixes and lengths. The test laptop also experienced intermittent CPU throttling. We didn't have simultaneous thermal flags for these two drives. One pair of sessions can't isolate a cause or tell you how fast 560 will run elsewhere.

## What changed

- **557 and 558.** We kept the copy scheduling, reduced repeated resource and descriptor work and limited compute translation to two expensive draw shapes. The launcher requests this path during Play and Prepare Shaders. Eligible draws keep their order and pixel stage. Other draws use native meshes. This still requires mesh support. The selective path also depends on a supported NVIDIA configuration and an available DXIL validator.
- **559.** We indexed buffer ranges in 2 MiB regions so an edit can skip unrelated views. Exact overlap checks still decide which views need work. We also shortened the time spent holding a write lock and removed unused worker statistics. In a synthetic test with 80,000 views and 80 edits, lookup time fell from 935.1 to 224 microseconds. A high-churn case went the other way, from 47.7 to 64.6 microseconds. Those are CPU test timings. Both drives above already had the earlier compute work.
- **560.** We kept the 559 renderer and added read-only thermal lights to the detailed F9 counter. The reader works off the render thread and samples about twice a second. Short events can fall between samples. Gray covers missing and stale readings. This display can't diagnose a past hitch or change hardware limits.

## Test setup and limits

Windows 11, Ryzen 9 5900HX, 32 GiB RAM, GeForce RTX 3070 Laptop GPU with 8 GiB, driver 621.47. Series S, 1920×1080 borderless, DLSS Performance preset K (960×544 internal), hardware ray tracing on, frame generation off, crowd and traffic at 75%, 1,024 MiB shader heap, 3,977 MiB streaming pool and a warm cache.

For 560 we checked the CPU and GPU readers against live sensors outside gameplay and exercised the warning and missing-data states with test inputs. We tested launcher handoff, shader preparation, repeat launch and the installer with a synthetic application. We also checked the update signature, tamper rejection and exclusion from stable updates. We haven't measured a full 560 gameplay session or a separate user's installation.

[Data](benchmark.json) · [Setup and sensor instructions](INSTALL.md) · [Previous 556 tests](https://github.com/realRMars/VIVI-o7/blob/v1.3.0/FINDINGS.md) · [Credits](CREDITS.md)
