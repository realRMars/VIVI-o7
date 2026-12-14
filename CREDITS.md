# Credits

Built on [LarpCity](https://github.com/larpcity/larp) v1.3.1 and its VIctory and Darner lineage. The small performance panel follows [VODKA](https://github.com/skuza-oss/vodka). Thanks to [Kisanae](https://github.com/larpcity/larp/pull/2253), [larping-clanker](https://github.com/larpcity/larp/pull/2694), [muffincobra](https://github.com/larpcity/larp/pull/3092), [MrHumanRebel](https://github.com/larpcity/larp/pull/5698) and [s3lverd](https://github.com/larpcity/larp/pull/4910) for the upload, texture preparation and descriptor work that informed this version. [Infatoshi/cs2.c](https://github.com/Infatoshi/cs2.c) inspired the reusable batch workspace and reference checks.

The o7 work includes bounded early texture placement, ordered transition batching, indexed descriptor history and paired stall measurements. The project owner drove the laptop tests. OpenAI Codex (GPT-6) assisted with implementation, review, offline testing and analysis.

## 560 preview

The selective compute translator adapts code from [cgz12345's NoMesh patch](https://github.com/cgz12345/larp-nomesh-patch/tree/daec7e03cd4b195de42c8365c831c629dd5b1583). See its [third-party notices](https://github.com/cgz12345/larp-nomesh-patch/blob/daec7e03cd4b195de42c8365c831c629dd5b1583/THIRD-PARTY-NOTICES.md). VIVI selects two draw shapes, retains native meshes elsewhere and adds the indexed buffer lookups, shorter writer locks, preview profile and thermal display. The project owner chose 559 after driving the laptop tests. OpenAI Codex (GPT-6) assisted with code, testing, measurements and packaging.

## 556 and the desktop package

We used [RiceDee’s work on direct constants](https://github.com/RiceDee/larp/commits/pr-3458-direct-constants), [LarpCity PR 3600](https://github.com/larpcity/larp/pull/3600) and [LarpCity PR 6364](https://github.com/larpcity/larp/pull/6364) as references for the three 556 experiments. Direct constants ship disabled. The GPU code checks native half precision support and validates retained index data before reuse. See [the tests](https://github.com/realRMars/VIVI-o7/blob/v1.3.0/FINDINGS.md) for tradeoffs.

VIVI adds the desktop installer, per-player profiles, local session reports, HUD placement, support-file verification and the native tray handoff. The VIVI art is supplied with the release. The operator chose the visual identity, tested the controls and accepted baseline 556. Implementation, analysis and packaging were assisted by OpenAI Codex (GPT-6).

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
