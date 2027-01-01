# Benchmark contract

## Recording: `bench/corpus/<name>.rec`
`BVREC1\n`, one line of JSON, `\n`, then the raw server-to-client bytes that follow ServerInit.
JSON: `{"name","width","height","encoding","updates","bytes","hash","workload","server"}`.
The stream ends exactly after the last FramebufferUpdate.
Pixel format of all recordings: 32 bpp, depth 24, little-endian, true colour, max 255, shifts R0 G8 B16.

`hash` (hex string, 16 digits): over the final framebuffer in row order, each pixel as u32 `R | G<<8 | B<<16` (top byte 0):
`h = 0xcbf29ce484222325; for each pixel: h = ((h ^ px) * 0x100000001b3) mod 2^64`.
For lossy (JPEG) recordings hashes may differ between libraries; store `<name>.ref.rgbx` (raw final framebuffer) too.

## Replay server: `bench/replay` (Rust, no dependencies outside std)
`replay FILE PORT [--ws]` listens on 127.0.0.1. For each connection: RFB 003.008, security type None only,
ServerInit with the recorded size, the recorded bytes, then one Bell message (byte 2), which marks the end.
It loads the file first, and drains client messages on another thread so it never stalls. It keeps the socket open until
the client closes. `--ws` speaks WebSocket (binary frames of 64 KiB, subprotocol `binary` echoed if offered).

## Native harness: `bench/rivals/<lib>/run.sh HOST PORT`
Headless. Requests the format above. Times from ServerInit received to the Bell processed. Prints one JSON line:
`{"lib","version","updates","wall_ms","cpu_ms","width","height","hash"}`; `cpu_ms` is user+sys of the process
(all threads) over the same interval.  Must be built with full optimisation (-O3 or the distributor's build).

## Browser harness: `bench/browser/index.html?lib=novnc|blood&url=ws://...`
Both libraries expose `new RFB(element, url)` and the documented `bell` event. Sets `window.result` to the same JSON
(`wall_ms` from the `connect` event to `bell`, with every queued frame on the canvas; hash through `getImageData()`).
