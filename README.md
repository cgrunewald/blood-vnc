# blood-vnc

[![Hemo-chan jumps for joy beside the name blood-vnc. Your other computer, in any window.](site/film.png)](https://cgrunewald.github.io/blood-vnc/)

[**Try it in your browser**](https://cgrunewald.github.io/blood-vnc/) · [Watch the film](https://cgrunewald.github.io/blood-vnc/#film) · [Speed](#speed) · [Build](#build)

A VNC client library written in Blood, made from the protocol's specifications alone. One core serves four hosts:

| Use it from | How | Where |
|---|---|---|
| Browsers | `new RFB(element, url)`, with the interface noVNC documents | `packages/web` |
| Rust | the `blood-vnc` crate | `crates/blood-vnc` |
| Blood | a dependency on the package `bv` | `core`, example in `examples/snapshot` |
| Terminals | `bvnc HOST`, drawn with the kitty graphics protocol | `terminal` |

The core does no I/O. You give it the server's bytes and a framebuffer; it gives you pixels, events and bytes to send.

## Build

You need Blood 0.0.25. The browser build also needs `wasm-ld`.

```sh
packages/web/build.sh                                      # packages/web/bv.wasm
cargo build --release                                      # compiles the core and links it
blood build bv.term.main --release -o build/bvnc           # the terminal viewer
```

### Browser

```js
import RFB from './rfb.js';           // bv.wasm and jpeg-worker.js must lie next to it, or set RFB.wasm and RFB.jpegWorker
const rfb = new RFB(document.querySelector('#screen'), 'wss://example.org/vnc', { credentials: { password } });
rfb.scaleViewport = true;
```

As with noVNC, the server must speak WebSocket, or a proxy such as websockify must stand before it. `packages/web/index.html` is a small viewer.

### Rust

```rust
let mut vnc = blood_vnc::Connection::open("127.0.0.1:5900", blood_vnc::Options::default())?;
for event in vnc.wait()? { /* Event::Frame: see vnc.client.pixels() and take_damage() */ }
```

`Client` is the same without a socket, for your own event loop.

### Terminal

```sh
VNC_PASSWORD=secret build/bvnc 192.168.1.5:1      # Ctrl+] leaves
```

In kitty it edits one image in place, and passes pixels through temporary files if the terminal runs on the same machine. `--tiles` suits terminals that can't edit images; `--inline` keeps everything in the terminal's own stream, as over SSH. Only kitty has been tested.

### Threads

Native builds decode JPEG, Tight and ZRLE on up to 8 threads. `Options::threads` in Rust and `bv_threads` in C change that; 1 uses only the caller's thread. In Blood, `Session.feed` stays on one thread, and `Session.feed_parallel` needs `std.tasks.Tasks` (provide `std.tasks.PoolTasks`) and the capability `.Scheduler` on the dependency.

All work is finished when the call returns, and the pixels are the same for any number of threads. The more input a call gets, the more it can share out, so read with a large buffer (1 MB in `Connection`). Tight and ZRLE are one long zlib stream each; it is cut where the server flushed it, after each rectangle, and what a piece copies from before its start is filled in afterwards (`core/inflate.blood`, `core/batch.blood`). Servers that don't flush get the same pixels, from one thread. So do small updates (less than 96 kB of zlib data at a time), where threads cost more than they save. Other encodings use one thread.

WebAssembly has one thread. In the browser, JPEG pictures go to up to 6 Web Workers (`jpeg-worker.js`), which need no special HTTP headers. If the page's policy forbids workers, the page decodes them itself. Set `RFB.jpegWorker = null` to do without.

## What it speaks

- **Security:** none, VNC password, Tight (none, VNC, Unix login), VeNCrypt's Plain, None and VNC without TLS.
- **Encodings:** raw, CopyRect, RRE, CoRRE, hextile, zlib, zlibhex, Tight (with JPEG), TRLE, ZRLE.
- **Extensions:** desktop resize both ways, pointer images, desktop name, continuous updates, fences, QEMU key codes, extra mouse buttons, power control, UTF-8 clipboard.

Missing: TLS, RSA-AES, Apple and Microsoft logins; H.264; progressive JPEG; repeater IDs; colour maps; input methods (IME) and on-screen keyboards in the browser. Without TLS a password or a session is only as safe as the network: use `wss://` or an SSH tunnel.

## Tests

```sh
blood test core
cargo test
packages/web/test/live.mjs     # Chromium against a real server; its first lines say how
```

`bench/CONTRACT.md` describes the recordings that every decoder is checked with, and `bench/run.py` runs the comparison. Results: `bench/results/RESULTS.md`.

## Speed

Decoding recorded 1920x1080 sessions, compared by elapsed time (`bench/results/RESULTS.md` has every number and the conditions):

- **noVNC 1.7.0, in Chromium:** 2.8 times as fast on average, each library in its better canvas mode, from 1.2 times (raw video) to 9.7 times.
- **LibVNCClient 0.9.15, native:** 1.8 times as fast on average. It uses one thread: blood-vnc is 2 to 3.6 times as fast where its threads help (JPEG, and large Tight and ZRLE updates), for 1.3 to 2 times the CPU time. On raw data, and on ZRLE with small updates, the two are level.
- **TigerVNC 1.16.2, native:** 1.9 times as fast on average with a little over half the CPU time. On JPEG video the two are level, and blood-vnc uses 1.8 times the CPU time.

## The website and the film

[The website](https://cgrunewald.github.io/blood-vnc/) runs blood-vnc live: a small VNC server in the page (`site/server.js`) sends it a desktop where Hemo-chan, Blood's mascot, lives (`site/desktop.js`). She is drawn by Anomaly's own rig, in Blood (`site/hemo`).

The film is written in Blood with [Bloodshot](https://github.com/anomalyco/bloodshot). Its windows are blood-vnc itself, recorded: in Chromium, and as `bvnc` in a real kitty. Beside them Hemo-chan is drawn directly. The recording is taken one picture at a time, so it shows what is drawn and not how fast; speed is in the figures, which are the averages above.

```sh
scripts/build-site.sh              # the website, to site/dist; --publish puts it online
film/make.sh BLOODSHOT_CHECKOUT    # the film; its first lines say what it needs
scripts/publish-npm.sh 0.1.0       # the npm package, to dist/npm, tried in a new app; --publish puts it on npm
```

## Clean room

`clean-room/POLICY.md` lists the sources that were allowed and who could see what.

## Licence

MIT. Hemo-chan and the typefaces belong to others: see `THIRD-PARTY-NOTICES.md`.
