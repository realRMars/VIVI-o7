# Run 533 versus 532

**Less time preparing work, no reliable FPS gain.** Run 533 closed normally after 12 minutes 19 seconds. The GPU observer finished and the launcher restored its previous executable. The launch settings matched run 532 apart from the new executable, cache lineage, session and latest save.

| Metric | 532 | 533 |
| --- | ---: | ---: |
| Busy time | 38 min 45 s | 9 min 45 s |
| Actual frames | 46,493 | 11,598 |
| Real FPS | 20.00 | 19.81 |
| Dense real FPS | 17.67 | 17.94 |
| Median of interval p95 | 60.30 ms | 59.55 ms |
| Median of dense p95 | 69.60 ms | 63.80 ms |
| Intervals reaching 100 ms | 110 / 453 (24.3%) | 18 / 114 (15.8%) |
| Intervals reaching 200 ms | 11 / 453 (2.4%) | 4 / 114 (3.5%) |
| Longest frame | 591.7 ms | 370.6 ms |
| CPU preparation | 10.70 ms | 9.45 ms |
| Dense CPU preparation | 16.50 ms | 11.10 ms |
| GPU gap before submission | 2.84 ms | 2.12 ms |
| GPU gap after submission | 3.56 ms | 4.17 ms |
| Dense gap before submission | 4.91 ms | 2.45 ms |
| Dense gap after submission | 4.30 ms | 4.35 ms |
| Dense graphics time | 44.49 ms | 45.15 ms |
| Geometry and other graphics included, overall graphics time | 41.87 ms | 41.34 ms |

Both runs start counting three summaries after the first interval with 2,000 draws per frame and keep intervals averaging at least 3,000 draws. FPS divides total real frames by total busy time with generation disabled. Other times use the median of available roughly five-second averages or reported percentiles. Three of 532's pre-submission samples were absent, including one dense sample. A hitch interval may contain multiple long frames. Intervals cannot establish a precise event count or one specific cause.

### Comparing similar workloads

| Draws per frame | 532 real FPS (intervals) | 533 real FPS (intervals) |
| --- | ---: | ---: |
| 6,500 to 7,499 | 18.37 (65) | 18.29 (21) |
| 7,500 or more | 17.17 (91) | 17.02 (8) |

533 had fewer of the very heavy scenes. The small pooled dense FPS increase disappears in both individual bands. There is no marker for driving. Excluding the first busy minute left 19.98 versus 19.97 FPS. These runs are observational, with different scene mixes, save positions and session lengths.

### Where the stalls remain

The median reported mip copy peak fell from 13.41 to 9.41 ms among intervals with a peak of 4 ms or more (431 of 453 versus 96 of 114). 533 recorded 201,881 uses of early texture preparation, 3,685 misses and 54,578 limited attempts. No extended descriptor ranges or gaps were recorded. There is no measured gain to credit to the larger history yet.

| End since first busy interval | Longest frame | Longest gap before submission | Longest gap after submission | Buffer send peak | Budget headroom |
| --- | ---: | ---: | ---: | ---: | ---: |
| 26.2 s | 330.6 ms | 131.60 ms | 5.27 ms | 88.42 ms | 1132 MiB |
| 31.6 s | 370.6 ms | 128.85 ms | 5.94 ms | 76.25 ms | 1132 MiB |
| 36.9 s | 279.4 ms | 105.63 ms | 4.98 ms | 48.40 ms | 1254 MiB |
| 472.4 s | 255.2 ms | 161.40 ms | 9.69 ms | 7.61 ms | 933 MiB |

The first three intervals had no texture staging creations. The last had a 152.41 ms staging creation, three competing allocations that lost the race, and a 66.46 ms mirror pass over 1,430 requests. Each value is a separate peak in that interval. These timings cannot be added. Of 114 largest post-submission gaps, 112 followed a copy wait. The maximum was 9.69 ms and the tag does not measure copy-engine time.

1. **Split buffer timings first.** SmallSend covers two separate stretches around texture processing. Time buffer collection, tile mapping, command recording, queue execution and signal, readback and sparse work separately. Pair counts and bytes with the same slow invocation. Keep consumer fences intact. Avoid comparing the changed parent timing boundaries with 532.
2. **Reduce redundant allocations.** Check for existing space again before a competing worker starts a new staging allocation. Test concurrent failure and cancellation, preserve ownership until all readers and GPU uses finish, and avoid blocking the submission thread behind a creator. The 152 ms outlier warrants a targeted test.
3. **Target actual graphics time.** Dense graphics alone is about 45 ms against a 33.33 ms frame budget at 30 FPS. First compare the expensive draw groups in like-for-like scenes. A shorter CPU wait cannot by itself guarantee the target.

### Memory

| Median | 532 all | 532 first 114 busy intervals | 533 all 114 |
| --- | ---: | ---: | ---: |
| Device VRAM in MiB | 7,360 | 6,682 | 6,673 |
| Process budget headroom in MiB | 413 | 1,020 | 1,161 |
| Private RAM in GiB | 19.46 | 18.08 | 17.62 |
| Resident working set in GiB | 15.74 | 14.97 | 9.85 |
| Long frames at least 200 ms, affected intervals | 11 | 2 | 4 |

The first 114 intervals covered 585.25 and 585.36 seconds of busy play. Their VRAM difference is just 9 MiB and private memory fell about 476 MiB. Full-run raw peaks were 7,709 and 7,153 MiB of device memory and 21.12 and 19.33 GiB of private memory. The 533 working set rose to about 15.3 GiB late while private memory dipped. That is compatible with a change in residency. A long-session leak is neither confirmed nor ruled out. No severe hitch required a nearly full budget.

The source HUD change is separate from both drives. See benchmark.json for aggregates and the four heavy intervals.
