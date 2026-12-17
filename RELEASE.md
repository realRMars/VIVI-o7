## VIVI o7 1.3.0 · The right stick is expensive

**Windows x64 users should download [VIVI-o7-Setup.exe](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.0/VIVI-o7-Setup.exe).** Check the [SHA-256 list](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.0/SHA256SUMS.txt) before opening. The ZIP with win-x64 in its name feeds the updater. The installer has no Windows publisher certificate.

Our RTX 3070 laptop was doing 24.78 real FPS standing still. We turned the camera and it did 18.97. The potato would like us to appreciate the view we already had.

### What you get

A Windows compatibility runtime, setup wizard, adjustable lime HUD, shader preparation, save import, local performance graphs and opt-in signed updates. Setup supplies the runtime. It also requires eleven verified libraries from the external v1.3.1 Windows FULL support archive. Use the setup download or a matching local copy. Bring your own complete, compatible local files. Choose the executable beside `MicrosoftGame.config`, check your settings, press **Apply** and **Play**. The first shader build can take a while. Close normally to see your results and **Play Again**.

The external support ZIP is 133,940,605 bytes. Its SHA-256 is `646510D49837CAD8B7EFC6ADB5B48A7E1ABCAD36DA95A07BEE05CDE66E6DD7A8`.

### Why this build exists

We tested one change at a time on a laptop with limited VRAM. Baseline 556 pairs native FP16 with RT index reuse. Direct constants stay off. Two short scripted trials per configuration averaged 20.79 real FPS with the pair versus 20.13 for the control. The worst frame rose from 146.9 to 167.3 ms. Hitches still need work.

Manual busy gameplay averaged **19.96 real FPS** and dense scenes **17.13** on a Ryzen 9 5900HX and 8 GB RTX 3070 Laptop GPU at 1080p DLSS Performance, RT on and frame generation off. We’re still chasing 30. The full report covers the misses, the hardware, the test method and the limits of what one potato can prove.

[Installation and prerequisites](INSTALL.md) · [Test results](FINDINGS.md) · [Source and build instructions](BUILD.md) · [Source and license notices](CREDITS.md) · [Report an issue](https://github.com/realRMars/VIVI-o7/issues)

Independent GPL-3.0-or-later project. Use only files you have permission to use. No commercial content, saves or vendor DLLs are included. Please keep raw logs, private data and commercial files out of reports.
