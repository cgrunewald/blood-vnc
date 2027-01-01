# Clean-room policy

blood-vnc is written from public specifications. It is an engineering separation, not legal advice.

## Roles
| Role | May read | Writes |
|---|---|---|
| Implementer (core, web, rust, terminal) | the sources listed below | everything except `bench/rivals/` |
| Benchmarker (separate agent, separate context) | rival docs, headers, source | `bench/rivals/`, `bench/corpus/`, `bench/replay/` |

The benchmarker reports to the implementer only: file paths, command lines, build status, timings, hashes, and
sizes. It never describes how a rival works. The implementer never opens `bench/rivals/`.

## Sources the implementer used
- RFC 6143, The Remote Framebuffer Protocol
- rfbproto.rst, the community RFB specification (github.com/rfbproto/rfbproto)
- noVNC `docs/API.md` only: the documented public interface, for compatibility. No noVNC source.
- kitty `docs/graphics-protocol.rst` and the kitty keyboard protocol documentation. No kitty source.
- RFC 1950, RFC 1951 (zlib, DEFLATE); ITU-T T.81 (JPEG); FIPS 46-3 (DES); X11 keysym values

## Known limit
The implementer is a language model whose training data may include VNC implementations. The separation above covers
what was read during this work; it cannot prove the absence of earlier exposure.
