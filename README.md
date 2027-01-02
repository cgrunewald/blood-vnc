# blood-vnc

[![blood-vnc, a VNC client for browsers, terminals, Rust and Blood](site/film.png)](https://cgrunewald.github.io/blood-vnc/)

blood-vnc is a VNC client library written in [Blood](https://github.com/anomalyco/blood). It runs in browsers as WebAssembly, in native Rust and Blood programs, and in the terminal as a viewer called `bvnc`.

[Live demo](https://cgrunewald.github.io/blood-vnc/) · [Video](https://cgrunewald.github.io/blood-vnc/#video) · [Benchmarks](#benchmarks) · [Limitations](#limitations)

| Platform | What you use | Source |
|---|---|---|
| Browser | the `RFB` class, modelled on noVNC's API | `packages/web` |
| Rust | the `blood-vnc` crate | `crates/blood-vnc` |
| Blood | the `bv` package | `core`, with an example in `examples/snapshot` |
| Terminal | `bvnc HOST`, which draws with the kitty graphics protocol | `terminal` |

The core does no networking of its own. You pass it bytes from the server and a framebuffer. It updates the pixels and gives you events and the bytes to send back.

It also has a [server](#server), for Rust and Blood: you show it a screen, and it sends VNC clients what changed.

## Build

You need Blood 0.0.25. The browser build also needs `wasm-ld`.

```sh
packages/web/build.sh                              # browser: packages/web/bv.wasm
cargo build --release                              # Rust crate
blood build bv.term.main --release -o build/bvnc   # terminal viewer
```

## Usage

### Browser

Serve `rfb.js`, `bv.wasm` and `jpeg-worker.js` from the same folder.

```html
<div id="screen" style="width: 1024px; height: 640px"></div>
<script type="module">
  import RFB from './rfb.js';

  const rfb = new RFB(document.querySelector('#screen'), 'wss://example.org/vnc');
  rfb.scaleViewport = true;
</script>
```

If the server needs a password, pass `{ credentials: { password: '...' } }` as the third argument.

Given a URL, `RFB` connects over WebSocket. If your VNC server only accepts TCP, run [websockify](https://github.com/novnc/websockify) in front of it. You can also pass an `RTCDataChannel` or an object with the same interface as a WebSocket.

If your bundler moves the other two files, set `RFB.wasm` and `RFB.jpegWorker` to their URLs before you connect. `packages/web/index.html` is a small working viewer.

### Rust

```rust
use blood_vnc::{Connection, Event, Options};

let mut vnc = Connection::open("127.0.0.1:5900", Options::default())?;
loop {
    for event in vnc.wait()? {
        if let Event::Frame = event {
            let (width, height) = vnc.client.size();
            let pixels = vnc.client.pixels();
            // draw them
        }
    }
}
```

`Connection` handles the TCP socket. To use your own event loop, use `Client`, which has no socket.

### Terminal

```sh
VNC_PASSWORD=secret build/bvnc 192.168.1.5:1
```

`:1` is the display number, so this connects to port 5901. Use `HOST::PORT` to give a port directly. Press Ctrl+] to disconnect.

`bvnc` needs a terminal that supports the kitty graphics protocol. Only kitty itself has been tested. In other terminals, `bvnc` draws many small images instead of updating one.

If the terminal is on the same machine, `bvnc` passes pixels to it in temporary files. Use `--inline` to turn that off.

### Threads

Native builds use up to 8 threads for JPEG, Tight and ZRLE. Small updates stay on one thread because splitting them would be slower. To change the limit, set `Options::threads` in Rust or call `bv_threads` in C. In Blood, `Session.feed` uses one thread and `Session.feed_parallel` uses several.

Read into a large buffer, because rectangles that arrive in the same call can be decoded in parallel. `Connection` uses 1 MiB.

In the browser, JPEG is decoded in up to 6 Web Workers and everything else on one thread. Set `RFB.jpegWorker = null` to turn the workers off.

## Supported features

- **Security types:** None, VNC password, Tight (None, VNC and Unix login), VeNCrypt without TLS (Plain, None and VNC)
- **Encodings:** Raw, CopyRect, RRE, CoRRE, Hextile, Zlib, ZlibHex, Tight (including JPEG), TRLE, ZRLE
- **Extensions:** desktop resizing, remote cursors, desktop name, continuous updates, fences, QEMU key codes, extra mouse buttons, power control, UTF-8 clipboard

## Server

`Server` is one client's connection, without I/O. `Guest` runs it over a TCP stream:

```rust
let server = blood_vnc::Server::new(800, 600, "my screen", Some("secret"));
let mut guest = blood_vnc::Guest::new(stream, server, Duration::from_millis(16))?;
loop {
    for request in guest.wait()? { /* keys, pointer, clipboard */ }
    guest.show(&pixels)?;  // RGBA; only what changed is sent
}
```

`cargo run --example serve -- 127.0.0.1:5900 secret` is a screen to paint on.

- **The library does not capture the desktop.** You give it the pixels, and it gives you the input to act on. `bvnc-serve` below does both.
- **Security types:** None, VNC password
- **Encodings:** Tight without JPEG, Hextile, Raw, in any true-colour pixel format
- **Extensions:** desktop size, remote cursors, desktop name, QEMU key codes, UTF-8 clipboard
- VNC passwords are weak: only 8 characters count, and nothing is encrypted. Listen on `127.0.0.1` and use a tunnel.

### bvnc-serve: a display, one window or one app

```sh
bvnc-serve --list                              # what can be shown
bvnc-serve --window "Invoice"                  # one window, by a part of its title or its id
bvnc-serve --app Safari                        # all windows of an app
bvnc-serve --display                           # everything, the default
bvnc-serve --window Notes --app Safari         # two at once, on ports 5900 and 5901
```

On Linux it also finds desktops by itself, so it can be started over SSH or by a daemon:

```sh
bvnc-serve --desktops                          # the desktops that run here
bvnc-serve --on wayland-1                      # one of them
bvnc-serve --inetd                             # serve the one client on the standard input, without a port
```

It listens on `127.0.0.1:5900`. `BVNC_PASSWORD` or `--password-file` sets a password, which it insists on for any other address. `--view-only` lets clients only look.

With `--window` and `--app`:

- Clients see nothing else, not even what covers the window. Its menus and sheets are shown.
- Clicks and keys reach nothing else. To be used, the window comes to the front, and the machine's own pointer moves.
- Clients only get what that app copies.
- When the window closes, the connection ends. While it is minimised, its last picture stays.

| System | Needs |
|---|---|
| macOS 14+ | Screen Recording and Accessibility in System Settings > Privacy & Security. Once a month macOS asks again, on its screen. One copy can run at a time. |
| Linux, X11 | Composite and XTEST, which X servers have. |
| Linux, Wayland | Hyprland, sway and others made with wlroots. Single windows and apps: Hyprland only. GNOME and KDE don't let it in. |

Its tests run on an X server and a sway of their own; on a Mac they use the screen, so only with `BVNC_TEST_SCREEN=1`.

## Limitations

- There is no TLS. Use `wss://` or an SSH tunnel on any network you don't trust.
- RSA-AES, Apple and Microsoft logins are not supported.
- H.264, progressive JPEG and colour maps are not supported.
- In the browser, input methods (IME) and on-screen keyboards don't work.
- The browser API covers part of noVNC's. Repeater IDs and server verification are missing, and `approveServer()` does nothing.

## Benchmarks

The benchmark replays 15 recorded 1920×1080 sessions. Each figure is the geometric mean of the speedups on those recordings.

| Compared with | Speedup | Range across recordings |
|---|---:|---:|
| noVNC 1.7.0, in Chromium | 2.8× | 1.2× to 9.7× |
| TigerVNC 1.16.2, native | 1.9× | 1.0× to 3.8× |
| LibVNCClient 0.9.15, native | 1.8× | 1.0× to 3.6× |

- The browser times include drawing to the canvas, in whichever canvas mode was faster for each library. blood-vnc draws at most once per screen refresh and noVNC draws every update, which accounts for part of the difference.
- blood-vnc uses up to 8 threads, so it also uses more CPU time: 5.8 s in total for the 15 recordings, compared with 5.4 s for TigerVNC and 3.6 s for LibVNCClient, which has one thread.
- On raw data, blood-vnc is about as fast as LibVNCClient. On JPEG video, it is about as fast as TigerVNC.
- Input delay, slow networks and memory use were not measured.

[`bench/results/RESULTS.md`](bench/results/RESULTS.md) has every result and the test setup.

## Tests

```sh
blood test core
cargo test
```

The browser test types shell commands into a real VNC desktop, so use a disposable one. It must run on this machine, have a VNC password, and have a terminal open at position (400, 300). It also needs clipboard support and desktop resizing.

```sh
node packages/web/test/live.mjs PLAYWRIGHT_DIR CHROMIUM PROXY_PORT VNC_PORT PASSWORD OUTPUT_DIR
```

The desktop's shell and Node must both be able to use `OUTPUT_DIR`.

## Clean-room implementation

blood-vnc was written from public specifications and API documentation. Its author did not read the source code of noVNC, TigerVNC or LibVNCClient during the work. A separate agent built those libraries for the benchmarks.

The author is a language model, so it may have seen VNC code in its training data. [`clean-room/POLICY.md`](clean-room/POLICY.md) lists the sources and rules.

## Website, video and npm package

```sh
scripts/build-site.sh              # build the website in site/dist; add --publish to deploy it
film/make.sh BLOODSHOT_CHECKOUT    # render the video; requirements are listed in the script
scripts/publish-npm.sh 0.1.0       # build and test the npm package; add --publish to release it
```

The website's demo connects to a small VNC server that runs in the page. The video was made with [Bloodshot](https://github.com/anomalyco/bloodshot) from recordings of the browser client in Chromium and `bvnc` in kitty. They were recorded frame by frame, so the video doesn't show real-time speed.

## Licence

MIT. Hemo-chan and the fonts have their own licences, listed in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
