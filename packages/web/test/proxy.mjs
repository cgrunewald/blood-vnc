// A WebSocket to TCP proxy and a file server, for tests. node proxy.mjs PORT HOST:PORT
import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';

const root = path.resolve(import.meta.dirname, '..');
const types = { '.js': 'text/javascript', '.html': 'text/html', '.wasm': 'application/wasm' };

export function serve(port, host, target) {
  const server = http.createServer((q, r) => {
    const file = path.join(root, path.normalize(new URL(q.url, 'http://x').pathname));
    if (!file.startsWith(root + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) { r.writeHead(404).end(); return; }
    r.writeHead(200, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' }).end(fs.readFileSync(file));
  });
  server.on('upgrade', (q, ws) => {
    const accept = createHash('sha1').update(q.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
    ws.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    ws.setNoDelay(true);
    const tcp = net.connect(target, host);
    tcp.setNoDelay(true);
    tcp.on('data', (d) => {
      // The shortest form of the length is the only valid one.
      const n = d.length, head = Buffer.alloc(n < 126 ? 2 : n < 65536 ? 4 : 10);
      head[0] = 0x82;
      head[1] = n < 126 ? n : n < 65536 ? 126 : 127;
      if (n >= 65536) head.writeBigUInt64BE(BigInt(n), 2); else if (n >= 126) head.writeUInt16BE(n, 2);
      ws.write(Buffer.concat([head, d]));
    });
    let buf = Buffer.alloc(0);
    ws.on('data', (d) => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 6) {
        let n = buf[1] & 127, at = 2;
        if (n === 126) { if (buf.length < 8) return; n = buf.readUInt16BE(2); at = 4; } else if (n === 127) { if (buf.length < 14) return; n = Number(buf.readBigUInt64BE(2)); at = 10; }
        if (buf.length < at + 4 + n) return;
        const body = Buffer.from(buf.subarray(at + 4, at + 4 + n));
        for (let i = 0; i < n; i++) body[i] ^= buf[at + (i & 3)];
        const op = buf[0] & 15;
        buf = buf.subarray(at + 4 + n);
        if (op === 8) { ws.end(); tcp.end(); return; }
        if (op <= 2) tcp.write(body);
      }
    });
    for (const [a, b] of [[ws, tcp], [tcp, ws]]) { a.on('close', () => b.destroy()); a.on('error', () => b.destroy()); }
  });
  return new Promise((done) => server.listen(port, '127.0.0.1', () => done(server)));
}

if (process.argv[1] === import.meta.filename) {
  const [host, target] = process.argv[3].split(':');
  await serve(Number(process.argv[2]), host, Number(target));
}
