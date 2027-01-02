// A VNC server in the page. It speaks RFB 3.8 over the interface of a WebSocket, so blood-vnc can't tell it from a
// real one: it sends a canvas in Hextile and takes the pointer and the keys.

const W16 = (v) => [v >> 8 & 255, v & 255];
const W32 = (v) => [v >>> 24, v >> 16 & 255, v >> 8 & 255, v & 255];

export class Server {
  binaryType = 'arraybuffer';
  readyState = 1;
  onmessage = null; onclose = null; onerror = null;
  /** What came and went, for those who want to know. */
  sent = 0; updates = 0; rects = 0;
  onpointer = null; onkey = null; ontext = null;
  #canvas; #context; #name;
  #state = 'version';
  #in = new Uint8Array(0);
  #last = null;
  #asked = false; #all = false;
  #shift = [16, 8, 0];
  #hextile = false;

  /** `canvas` is the screen. Call `show()` after drawing on it. */
  constructor(canvas, name) {
    this.#canvas = canvas;
    this.#context = canvas.getContext('2d', { willReadFrequently: true });
    this.#name = new TextEncoder().encode(name);
    queueMicrotask(() => this.#send(new TextEncoder().encode('RFB 003.008\n')));
  }

  close() { this.readyState = 3; }

  send(data) {
    const more = new Uint8Array(data.buffer ?? data, data.byteOffset ?? 0, data.byteLength), all = new Uint8Array(this.#in.length + more.length);
    all.set(this.#in); all.set(more, this.#in.length);
    this.#in = all;
    for (let n; (n = this.#take(this.#in)) > 0;) this.#in = this.#in.slice(n);
  }

  #send(bytes) {
    if (this.readyState !== 1) return;
    this.sent += bytes.length;
    const data = bytes instanceof Uint8Array ? bytes : Uint8Array.from(bytes);
    const message = { data: data.buffer.slice(data.byteOffset, data.byteOffset + data.length) };
    // Later, as a socket would: the client may be in the middle of something.
    queueMicrotask(() => this.onmessage?.(message));
  }

  /** Handles one message. Returns its length, or 0 if it isn't complete yet. */
  #take(d) {
    const v = new DataView(d.buffer, d.byteOffset, d.length);
    if (!d.length) return 0;
    switch (this.#state) {
      case 'version': if (d.length < 12) return 0; this.#state = 'security'; this.#send([1, 1]); return 12;
      case 'security': this.#state = 'init'; this.#send([0, 0, 0, 0]); return 1;
      case 'init':
        this.#state = 'ready';
        this.#send([...W16(this.#canvas.width), ...W16(this.#canvas.height), 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0, ...W32(this.#name.length), ...this.#name]);
        return 1;
    }
    const need = (n) => d.length >= n;
    switch (d[0]) {
      case 0: if (!need(20)) return 0;
        if (d[4] !== 32 || d[6] || !d[7]) throw new Error('only 32-bit little-endian true colour');
        this.#shift = [d[14], d[15], d[16]]; return 20;
      case 2: { if (!need(4)) return 0; const n = v.getUint16(2); if (!need(4 + n * 4)) return 0;
        for (let i = 0; i < n; i++) if (v.getInt32(4 + i * 4) === 5) this.#hextile = true;
        return 4 + n * 4; }
      case 3: if (!need(10)) return 0; this.#asked = true; if (!d[1]) this.#all = true; this.#answer(); return 10;
      case 4: if (!need(8)) return 0; this.onkey?.(v.getUint32(4), d[1] !== 0); return 8;
      case 5: if (!need(6)) return 0; this.onpointer?.(v.getUint16(2), v.getUint16(4), d[1]); return 6;
      case 6: { if (!need(8)) return 0; const n = Math.abs(v.getInt32(4)); return need(8 + n) ? 8 + n : 0; }
      default: throw new Error(`message ${d[0]} is not one that this server knows`);
    }
  }

  /** Sends what has changed on the canvas, if the client has asked for more. */
  show() { this.#answer(); }

  #answer() {
    if (!this.#asked || this.#state !== 'ready') return;
    const { width, height } = this.#canvas, now = new Uint32Array(this.#context.getImageData(0, 0, width, height).data.buffer);
    const old = this.#all ? null : this.#last, rects = [];
    // Changed 16-pixel tiles, joined along each row.
    for (let y = 0; y < height; y += 16) {
      let from = -1;
      for (let x = 0; x <= width; x += 16) {
        const dirty = x < width && (!old || differs(now, old, width, x, y, Math.min(16, width - x), Math.min(16, height - y)));
        if (dirty && from < 0) from = x;
        if (!dirty && from >= 0) { rects.push([from, y, Math.min(x, width) - from, Math.min(16, height - y)]); from = -1; }
      }
    }
    if (!rects.length) return;
    const out = new Out();
    out.put(0, 0, ...W16(rects.length));
    for (const [x, y, w, h] of rects) {
      out.put(...W16(x), ...W16(y), ...W16(w), ...W16(h), ...W32(this.#hextile ? 5 : 0));
      if (this.#hextile) for (let i = 0; i < w; i += 16) this.#tile(out, now, width, x + i, y, Math.min(16, w - i), h);
      else for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) this.#pixel(out, now[(y + j) * width + x + i]);
    }
    this.#last = now; this.#asked = this.#all = false;
    this.updates++; this.rects += rects.length;
    this.#send(out.bytes());
  }

  #pixel(out, p) {
    const [r, g, b] = this.#shift, v = (p & 255) << r | (p >> 8 & 255) << g | (p >> 16 & 255) << b;
    out.put(v & 255, v >> 8 & 255, v >> 16 & 255, v >>> 24);
  }

  /** One Hextile tile: a background and runs of other colours, or its pixels if that is shorter. */
  #tile(out, px, width, x, y, w, h) {
    const count = new Map();
    for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const p = px[(y + j) * width + x + i]; count.set(p, (count.get(p) ?? 0) + 1); }
    let back = 0, most = 0;
    for (const [p, n] of count) if (n > most) { back = p; most = n; }
    const runs = [];
    for (let j = 0; j < h; j++) for (let i = 0; i < w;) {
      const p = px[(y + j) * width + x + i]; let n = 1;
      while (i + n < w && px[(y + j) * width + x + i + n] === p) n++;
      if (p !== back) runs.push([p, i, j, n]);
      i += n;
    }
    if (runs.length > 255 || runs.length * 6 + 6 >= w * h * 4) {
      out.put(1);
      for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) this.#pixel(out, px[(y + j) * width + x + i]);
      return;
    }
    out.put(runs.length ? 2 | 8 | 16 : 2);
    this.#pixel(out, back);
    if (!runs.length) return;
    out.put(runs.length);
    for (const [p, i, j, n] of runs) { this.#pixel(out, p); out.put(i << 4 | j, n - 1 << 4); }
  }
}

function differs(a, b, width, x, y, w, h) {
  for (let j = y; j < y + h; j++) for (let i = j * width + x; i < j * width + x + w; i++) if (a[i] !== b[i]) return true;
  return false;
}

class Out {
  #b = new Uint8Array(65536); #n = 0;
  put(...v) {
    if (this.#n + v.length > this.#b.length) { const b = new Uint8Array(this.#b.length * 2); b.set(this.#b); this.#b = b; }
    for (const x of v) this.#b[this.#n++] = x;
  }
  bytes() { return this.#b.slice(0, this.#n); }
}
