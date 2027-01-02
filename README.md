# blood-vnc

[![blood-vnc, a VNC client for browsers, terminals, Rust and Blood, and a server that can share one window](site/film.png)](https://cgrunewald.github.io/blood-vnc/)

blood-vnc is a VNC client and server written in [Blood](https://github.com/anomalyco/blood) and Rust. The client runs in browsers as WebAssembly, in native Rust and Blood programs, and in the terminal as a viewer called `bvnc`. The server, `bvnc-serve`, shares a whole desktop, one app or a single window from Linux or a Mac.

[Live demo](https://cgrunewald.github.io/blood-vnc/) · [Video](https://cgrunewald.github.io/blood-vnc/#video) · [Server](#server) · [Benchmarks](#benchmarks) · [Limitations](#limitations)

| Platform | What you use | Source |
|---|---|---|
| Browser | the `RFB` class, modelled on noVNC's API | `packages/web` |
| Rust | the `blood-vnc` crate | `crates/blood-vnc` |
| Blood | the `bv` package | `core`, with an example in `examples/snapshot` |
| Terminal | `bvnc HOST`, which draws with the kitty graphics protocol | `terminal` |
| Server | `bvnc-serve`, which shares a desktop, an app or a window | `crates/bvnc-serve` |

The core does no networking of its own. You pass it bytes from the server and a framebuffer. It updates the pixels and gives you events and the bytes to send back.

## Build

You need Blood 0.0.25. The browser build also needs `wasm-ld`, and the Rust library and the server need Rust.

```sh
packages/web/build.sh                              # browser: packages/web/bv.wasm
cargo build --release                              # Rust crate, and the server: target/release/bvnc-serve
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

## Supported client features

- **Security types:** None, VNC password, Tight (None, VNC and Unix login), VeNCrypt without TLS (Plain, None and VNC)
- **Encodings:** Raw, CopyRect, RRE, CoRRE, Hextile, Zlib, ZlibHex, Tight (including JPEG), TRLE, ZRLE
- **Extensions:** desktop resizing, remote cursors, desktop name, continuous updates, fences, QEMU key codes, extra mouse buttons, power control, UTF-8 clipboard

## Server

`bvnc-serve` shares your desktop, one window or all windows of one app. Any VNC client that supports the features below should be able to connect; it has only been tested with blood-vnc's own clients. After building, it is in `target/release`.

```sh
bvnc-serve --list                          # list the windows you can share
bvnc-serve --window Notes                  # share one window, by its id or part of its title
bvnc-serve --app Safari                    # share all windows of an app
bvnc-serve                                 # share the whole display
bvnc-serve --window Notes --app Safari     # share two things, on ports 5900 and 5901
```

If several titles match equally well, it shares only one of them. Use the id from `--list` to be sure.

It listens on `127.0.0.1:5900`. Use `--listen` to change that, and `--view-only` to ignore input from clients. Set a password with `BVNC_PASSWORD` or `--password-file`. It won't listen on any other address without one.

VNC passwords are weak: only the first 8 bytes count, and the connection isn't encrypted. To reach another machine, keep the server on `127.0.0.1` and use an SSH tunnel.

When you share a window or an app:

- Clients see only its windows, including menus, even when something else covers them.
- Clicks and typing go to those windows. This brings them to the front and moves the computer's own pointer.
- Clients get text copied in the shared app, not in others. On Wayland and macOS this goes by which app is in front, so a background program that copies something at that moment can get through.
- A minimised window keeps its last picture. The connection ends when the window closes.

This is not a sandbox. On Linux, a client can still trigger your desktop's keyboard shortcuts, and whoever connects can do anything the shared app can do. Use `--view-only` with people you don't trust: it turns off their input and the clipboard.

| System | Requirements |
|---|---|
| macOS 14 or later | Allow Screen Recording and Accessibility in System Settings > Privacy & Security. macOS asks again once a month. Only one copy can run at a time. |
| Linux, X11 | The Composite, XFixes and XTEST extensions, which most X servers have. |
| Linux, Wayland | Hyprland, sway or another compositor based on wlroots. Sharing a window or an app works only on Hyprland. GNOME and KDE are not supported. |

On Linux you can also start it over SSH or from another program:

```sh
bvnc-serve --desktops                      # list the desktops running on this machine
bvnc-serve --on wayland-1                  # share one of them
bvnc-serve --inetd                         # serve one client on standard input, without opening a port
```

### Server library

To share your own program's output instead of a desktop, use the library. Make a `Guest` for each TCP connection you accept. `wait` returns the client's input, and `show` takes your RGBA pixels and sends what changed.

```rust
// stream: a TcpStream; pixels: 800 × 600 × 4 bytes
let server = blood_vnc::Server::new(800, 600, "my screen", Some("secret"));
let mut guest = blood_vnc::Guest::new(stream, server, Duration::from_millis(16))?;
loop {
    for request in guest.wait()? { /* keys, pointer, clipboard */ }
    guest.show(&pixels)?;
}
```

To handle the connection yourself, use `Server` directly. [`examples/serve.rs`](crates/blood-vnc/examples/serve.rs) is a small drawing program that uses both; run it with `cargo run --example serve -- 127.0.0.1:5900 secret`.

- **Security types:** None, VNC password
- **Encodings:** Tight without JPEG, Hextile, Raw
- **Extensions:** desktop resizing, remote cursors, desktop name, QEMU key codes, UTF-8 clipboard

## Limitations

- There is no TLS. Use `wss://` or an SSH tunnel on any network you don't trust.
- RSA-AES, Apple and Microsoft logins are not supported.
- H.264, progressive JPEG and colour maps are not supported.
- In the browser, input methods (IME) and on-screen keyboards don't work.
- The browser API covers part of noVNC's. Repeater IDs and server verification are missing, and `approveServer()` does nothing.

## Benchmarks

The benchmark replays 15 recorded 1920×1080 sessions. Each speedup is the geometric mean of the speedups on those recordings.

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

On Linux, the `bvnc-serve` tests need Xvfb, sway and Python with GTK 3, and run on displays of their own. On a Mac they take over the screen, so they only run with `BVNC_TEST_SCREEN=1`.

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
scripts/build-site.sh              # build the website in site/dist; --publish replaces the gh-pages branch
film/make.sh BLOODSHOT_CHECKOUT    # render the video; requirements are listed in the script
scripts/publish-npm.sh 0.1.0       # build and test the npm package; add --publish to release it
```

The website's demo connects to a small VNC server that runs in the page. The video was made with [Bloodshot](https://github.com/anomalyco/bloodshot) from recordings of the browser client in Chromium, `bvnc` in kitty and `bvnc-serve` sharing a window. They were recorded frame by frame, so the video doesn't show real-time speed.

## Licence

MIT. Hemo-chan and the fonts have their own licences, listed in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
