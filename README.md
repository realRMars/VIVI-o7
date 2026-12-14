# VIVI o7 560 Preview · Check Engine

[Download the Windows x64 installer](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.1-preview.1/VIVI-o7-Setup.exe) · [Checksums](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.1-preview.1/SHA256SUMS.txt) · [Setup guide](https://github.com/realRMars/VIVI-o7/blob/v1.3.1-preview.1/INSTALL.md) · [Stable 1.3.0](https://github.com/realRMars/VIVI-o7/releases/tag/v1.3.0)

VIVI o7 is a Windows x64 compatibility runtime and launcher for one supported file layout. It brings together work from LarpCity, VODKA, BandAid and the NoMesh project. The first machine we built it for was an 8 GiB laptop GPU that had a very strong opinion about busy scenery.

My semi keeps breaking down. Every time I think I can afford a new laptop fan, the truck finds out I have money. So my broke ass put a check-engine light in VIVI.

I kept turning the camera toward the busiest part of the scene and watching the frame rate fall apart. We tried changing the resolution, moving work between threads and teaching the renderer to quit looking up the same things over and over. Run 559 was the first one in a while where I wanted to keep playing. That's the version I kept under the hood for 560.

## Getting started

Use **VIVI-o7-Setup.exe** for a separate **VIVI o7 Preview** installation. You need your own compatible files. The wizard checks prerequisites and can fetch the matching support libraries. This preview starts with its own profile and shader cache. Back up your saves before using **Your system → Import saves**. The first compile can take a while. Keep the old shortcut if you want to go back.

Press **F9** until you see the detailed counter. Green means the sampled flags are clear, red means a flag is active, and gray means we don't have a current reading. For CPU lights, leave HWiNFO Sensors running with Shared Memory Support enabled. The NVIDIA light works independently. The lights only read sensors.

Setup needs a modern GPU with mesh shaders, enhanced barriers and hardware ray tracing. PowerShell 7.2 or newer and the x64 Visual C++ runtime are required. See [installation](INSTALL.md) for the exact support archive, prerequisites and player data locations. No commercial content is included.

## What we saw on the laptop

The RTX 3070 Laptop averaged **21.97 real FPS** in 559, up from 17.33 in 558 with frame generation off. About 28% of the measured windows had a frame of 100 ms or more, down from 65%. The worst frame still took **804 ms**. I could feel that one.

My Ryzen 9 5900HX has been throttling intermittently. The drives differed in length and scenery, and the new lights came along after we measured them. I can't tell you which hitches came from the laptop. Your numbers may look different. We're still chasing 30 real FPS.

[Results and tradeoffs](FINDINGS.md) · [Benchmark data](benchmark.json) · [Source build](BUILD.md) · [Credits and notices](CREDITS.md) · [License](LICENSE)

[Report a bug or suggest a change](https://github.com/realRMars/VIVI-o7/issues) · [Buy me a coffee](https://buymeacoffee.com/realrmars)
