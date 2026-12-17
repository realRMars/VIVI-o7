# VIVI o7 · Windows x64 · 560 preview

Download **VIVI-o7-Setup.exe** from the [560 preview](https://github.com/realRMars/VIVI-o7/releases/tag/v1.3.1-preview.1). Use the separate **VIVI o7 Preview** folder and shortcut. The preview has its own player data, so expect a fresh shader build. To continue a save, back up your stable profile first and use **Your system → Import saves**. For the previous version, launch the original shortcut or use [stable 1.3.0](https://github.com/realRMars/VIVI-o7/releases/tag/v1.3.0).

## What to bring

- A current 64-bit Windows PC, .NET Framework 4.8, a modern DirectX 12 GPU with enhanced barriers, mesh shaders and hardware ray tracing, and a current driver. The measured configuration is in the [results](https://github.com/realRMars/VIVI-o7/blob/v1.3.1-preview.1/FINDINGS.md). Other hardware can behave differently.
- PowerShell 7.2 or later installed for x64 in Program Files. The wizard offers **Install PowerShell 7** and **Visual C++ x64**. If Windows Package Manager is unavailable, use [Microsoft’s x64 MSI](https://learn.microsoft.com/en-us/powershell/scripting/install/install-powershell-on-windows). Finish the Microsoft installer and press **Check again**.
- Your own complete, compatible, unpacked files on a local drive. Locate the original x64 executable beside `MicrosoftGame.config`. Leave the manifest and data folders together. This build supports a specific layout. Selecting an arbitrary program will fail. No commercial content, access keys or saves come with VIVI.
- Roughly 850 MiB free for installation and several extra GiB on your Windows profile drive. Shader caches, backups and reports grow over time. Use only files you have permission to use.

## From download to Play

1. Compare the SHA-256 of **VIVI-o7-Setup.exe** with the release checksums before opening it. The installer has no Windows publisher certificate. Leave security protections enabled. Run the installer and check the prerequisites.
2. In **Support files**, select **Download** to request the external v1.3.1 Windows FULL support archive. The installer includes the VIVI runtime and compiled shader replacements, but it needs eleven libraries from this specific release. If the download is unavailable, use **Choose ZIP** for a matching local copy or **Choose bin folder** for its extracted bin folder. Setup verifies the files before copying them.
   - The original ZIP is 133,940,605 bytes. Its SHA-256 is `646510D49837CAD8B7EFC6ADB5B48A7E1ABCAD36DA95A07BEE05CDE66E6DD7A8`.
   - The support archive has its own version number. Use the VIVI 560 Preview installer for this guide.
3. Choose your own executable under **Your folders**, or choose it later under **Your system**. The wizard checks the executable and manifest. Full compatibility is determined at launch. Pick a new, writable install folder separate from your content and other builds. Keep the shortcut if you want one.
4. Open **VIVI o7.exe**. Check the GPU and files under **Your system**. If asked to select the runtime, choose the executable in the installed `Runtime` folder. Keep its original filename so the launcher can verify it. Select **Apply**, then **Play**. Each Play creates its own local session and reuses the same player profile. There is no numbered setup script, extra account or per-session download.
5. First compilation can take a long time. You can use **Prepare shaders** first. It uses a separate temporary profile and shares the cache. Later starts are usually faster. New scenes, driver updates and changes in graphics can still cause compilation.
6. Close the program normally. The launcher waits in the tray while you play. After the runtime exits it returns to Overview. A short session may have too few samples for the graph. Check the results, then press **Play Again**. Leave the tray helper running while you play. Ending it can interrupt the session.

The optional compute path checks two specific mesh workloads on supported NVIDIA hardware. It needs a compatible x64 DXIL validator from the Windows SDK. Without that check, VIVI keeps native mesh rendering. The other buffer fixes still apply.

## A good starting point

Try Series S, 1080p borderless and frame generation off. The starter selects DLSS Performance on detected RTX GPUs and FSR on other adapters. The RTX 3070 Laptop GPU starts with the measured 3,977 MiB streaming pool. Other GPUs start on Auto. If memory pressure or stutter rises, use Auto. The 60 FPS limit is a ceiling. Our test laptop has yet to introduce itself to that ceiling.

- **Graphics** offers 1080p, 1440p and 2160p, console profiles, frame caps and image tuning. Series X can need more memory. The memory meter is a snapshot. Changes can rebuild resources and exceed the current budget. Save progress first.
- **Frame generation** starts off. Upscaling and generated frames are separate. Availability depends on the adapter, driver and installed providers. Use real FPS to compare performance. The test laptop used no frame generation.
- **F9** cycles the counter. Use **FPS counter** to move it. **F10** opens live controls. Hold **V** or **R3** to preview. Use **Apply** to commit edits. Some options require a new session. The dialogue gain starts at +8 dB. Reduce it if voices sound too loud.
- **Import saves** in **Your system** checks the profile and backs up the current set before replacement. Keep your own backup too. **Mods & patches** starts with external code off. Only enable files you trust. They run with your permissions.
- **Updates & help** includes optional automatic stable updates, release notes and issue links. Automatic checks start off. Updates use a signed manifest. The Windows installer and update signature are separate.

## Thermal lights in F9

Press F9 for the detailed counter. Green means the current flags are clear. Red means a limit is active. Gray means unavailable. CPU HTC and LIM report processor throttling. EXT means an external signal reached the processor. GPU LIM reports an NVIDIA thermal slowdown.

For the Ryzen CPU flags, open [HWiNFO](https://www.hwinfo.com/) Sensors and click the gear. Choose **Main Settings** below **Change Font**, then **General / User Interface → Shared Memory Support**. Leave Sensors running or minimized. The [free edition](https://www.hwinfo.com/licenses/) turns sharing off after 12 hours. The independent GPU light needs a supported NVIDIA driver and one visible NVIDIA GPU. Brief events can occur between samples. VIVI changes no thermal controls.

## Your files and troubleshooting

Settings, saves, cache and session logs live under `%LOCALAPPDATA%\VIVI o7 Preview\Player`. Back up this folder before changing installations. Keep original files intact. Setup avoids overwriting an existing installation. Use **Updates & help** for later versions.

If verification fails, check the selected paths and the exact support release. If an interrupted run leaves a pending session, close any remaining instances and restart Windows before seeking help. Avoid deleting session markers or replacing DLLs piecemeal.

[Report an issue](https://github.com/realRMars/VIVI-o7/issues). Include VIVI version, hardware, driver, settings, cold or warm cache and the shortest reproduction. Share aggregate numbers and redacted error text only. Keep raw logs, names, personal paths, screenshots, original files, saves and cache private. If the whole PC restarts, stop testing and describe that separately from an application crash.

[License notices](https://github.com/realRMars/VIVI-o7/blob/codex/vivi-560-preview/CREDITS.md) · [Release source](https://github.com/realRMars/VIVI-o7/tree/v1.3.1-preview.1) · GPL-3.0-or-later · [Support VIVI](https://buymeacoffee.com/realrmars)
