# Benchmark results

Decoding of recorded sessions, 1920x1080, sent by a local replay server as fast as the client reads. Lower is better.

- **Machine:** AMD Ryzen AI Max+ PRO 495, 32 threads, CPU governor `powersave`, in use for other work. The runner waits for a quiet moment before each recording; `load` in results.json is the number of other running threads it settled for.
- **Rivals:** LibVNCClient 0.9.15 and TigerVNC's client library 1.16.2 (both `-O3 -march=native`, with libjpeg-turbo 3.2.2 and zlib-ng 2.3.3), noVNC 1.7.0 (unmodified). TigerVNC and native blood-vnc use several threads (blood-vnc up to 8), LibVNCClient one. In the browser, blood-vnc decodes JPEG in up to 6 workers, and noVNC leaves JPEG to the browser.
- **blood-vnc:** native through the Rust crate, built for x86-64-v3; in Chromium as WebAssembly with 128-bit SIMD.
- **Runs:** medians of 7 native, 6 GPU canvas, 4 software canvas, after a warm-up. The libraries take turns.
- **Browser time** ends when the picture is on the canvas. blood-vnc paints at most once per screen refresh, noVNC every update; that is part of the difference. Browser CPU time covers all of Chromium.
- **Pictures:** every lossless recording gives exactly the same pixels in all libraries. On JPEG, blood-vnc differs from libjpeg-turbo by 0.07 to 0.22 of 255 levels on average and by 12 at most. It enlarges the colour planes by repeating samples, which is probably the main cause, and is also a little less work.
- Compare libraries within a row. Rows hold different numbers of updates.
- **Not measured:** delay from key press to picture, slow networks, memory.

## Native

Milliseconds, median: elapsed (CPU). Bold is the least elapsed time.

| recording | blood-vnc | LibVNCClient | TigerVNC |
|---|---:|---:|---:|
| desktop-raw | **6.4** (6.0) | 6.5 (5.4) | 15.8 (29.7) |
| desktop-hextile | **22.7** (21.8) | 27.4 (26.4) | 37.9 (90.3) |
| desktop-zrle | **34.4** (33.8) | 35.5 (34.6) | 77.9 (164) |
| desktop-tight | **38.8** (36.9) | 48.0 (46.0) | 66.8 (155) |
| desktop-tightjpeg | **46.6** (174) | 104 (101) | 56.6 (173) |
| scroll-raw | **17.0** (12.9) | 17.5 (11.1) | 23.5 (39.1) |
| scroll-hextile | **43.7** (42.1) | 66.7 (57.5) | 71.6 (140) |
| scroll-zrle | **261** (1015) | 519 (509) | 729 (943) |
| scroll-tight | **218** (817) | 548 (541) | 534 (720) |
| scroll-tightjpeg | **215** (1198) | 757 (751) | 296 (1048) |
| video-raw | **14.2** (10.9) | 14.6 (8.0) | 16.4 (21.6) |
| video-hextile | **18.1** (17.2) | 35.1 (23.9) | 47.9 (59.3) |
| video-zrle | **199** (943) | 542 (534) | 753 (797) |
| video-tight | **179** (790) | 641 (631) | 594 (632) |
| video-tightjpeg | 113 (699) | 370 (363) | **110** (399) |

## Chromium, canvas on the GPU

Milliseconds, median: elapsed (CPU). Bold is the least elapsed time.

| recording | blood-vnc | noVNC |
|---|---:|---:|
| desktop-raw | **106** (320) | 473 (925) |
| desktop-hextile | **97.8** (265) | 931 (1620) |
| desktop-zrle | **73.9** (185) | 303 (790) |
| desktop-tight | **75.5** (195) | 207 (515) |
| desktop-tightjpeg | **194** (590) | 584 (1450) |
| scroll-raw | **369** (1010) | 779 (2045) |
| scroll-hextile | **437** (1135) | 2646 (5305) |
| scroll-zrle | **1052** (1895) | 2754 (5140) |
| scroll-tight | **972** (1815) | 2471 (3930) |
| scroll-tightjpeg | **719** (3600) | 2788 (6145) |
| video-raw | **282** (805) | 332 (1100) |
| video-hextile | **356** (940) | 1493 (3275) |
| video-zrle | **1080** (1910) | 2280 (3585) |
| video-tight | **1006** (1740) | 2092 (3045) |
| video-tightjpeg | **373** (1970) | 1084 (2270) |

## Chromium, software canvas

Milliseconds, median: elapsed (CPU). Bold is the least elapsed time.

| recording | blood-vnc | noVNC |
|---|---:|---:|
| desktop-raw | **110** (325) | 464 (740) |
| desktop-hextile | **96.0** (250) | 1392 (1720) |
| desktop-zrle | **84.8** (190) | 1326 (1600) |
| desktop-tight | **68.2** (165) | 1069 (1315) |
| desktop-tightjpeg | **223** (640) | 1908 (2825) |
| scroll-raw | **333** (865) | 476 (1030) |
| scroll-hextile | **482** (1155) | 1317 (2160) |
| scroll-zrle | **1041** (1720) | 3251 (4290) |
| scroll-tight | **991** (1740) | 2980 (4130) |
| scroll-tightjpeg | **682** (3280) | 3577 (6155) |
| video-raw | **302** (805) | 394 (910) |
| video-hextile | **373** (1015) | 669 (1355) |
| video-zrle | **1117** (1830) | 2552 (3440) |
| video-tight | **1090** (1770) | 2284 (3155) |
| video-tightjpeg | **334** (1865) | 1468 (2480) |
