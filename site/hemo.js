// Draws Hemo-chan. The rig (hemo.wasm, from site/hemo) says what to draw; this plays it on a canvas.
let module = null;
const load = (url) => (module ??= fetch(url).then((r) => r.arrayBuffer()).then((b) => WebAssembly.compile(b)));

export class Hemo {
  /** `seed` decides when she blinks and what she does when nobody is looking. */
  static async create(seed = 7, url = new URL('./hemo.wasm', import.meta.url)) { return new Hemo(await load(url), seed); }

  constructor(compiled, seed) {
    this.e = new WebAssembly.Instance(compiled, {}).exports;
    this.e.__wasm_call_ctors?.();
    this.h = this.e.hemo_new(seed);
    this.p = this.e.blood_alloc(8192 * 4, 16) >>> 0;
    this.n = 0;
  }

  /** Moves her on. `look` is where the pointer is, seen from her, in units of her own size of 100; null for none. */
  step(seconds, look = null) {
    for (let left = seconds; left > 1e-6; left -= 1 / 60) {
      const near = look ? Math.max(0, 1 - Math.max(0, Math.hypot(look.x, look.y) - 45) / 60) : 0;
      this.n = this.e.hemo_step(this.h, Math.min(left, 1 / 60), look?.x ?? 0, look?.y ?? 0, look ? 1 : 0, near);
    }
  }

  tap() { this.e.hemo_tap(this.h); }
  /** Moves her mouth; `loud` and `bright` go from 0 to 1. */
  speak(loud, bright = 0.5) { this.e.hemo_speak(this.h, loud, bright, loud > 0 ? 1 : 0); }
  /** Gives her a microphone, and the beat to sing to. Null takes it away. */
  sing(beat, energy = 0.9) { this.e.hemo_idol(this.h, beat === null ? 0 : 1, beat ?? 0, energy); }

  /** Draws her into a square of `size` with its corner at (x, y); her feet are at 95% of its height. */
  draw(c, x, y, size) {
    this.e.hemo_commands(this.h, this.p, this.n);
    const d = new Float32Array(this.e.memory.buffer, this.p, this.n);
    const ink = (i) => `rgb(${d[i]} ${d[i + 1]} ${d[i + 2]} / ${Math.min(1, Math.max(0, d[i + 3]))})`;
    c.save();
    c.translate(x, y);
    c.scale(size / 100, size / 100);
    c.lineCap = c.lineJoin = 'round';
    for (let i = 0; i < d.length;) {
      switch (d[i++]) {
        case 1: c.save(); break;
        case 2: c.restore(); break;
        case 3: c.translate(d[i], d[i + 1]); i += 2; break;
        case 4: c.rotate(d[i]); i += 1; break;
        case 5: c.scale(d[i], d[i + 1]); i += 2; break;
        case 6: c.transform(d[i], d[i + 1], d[i + 2], d[i + 3], d[i + 4], d[i + 5]); i += 6; break;
        case 7: c.globalAlpha = d[i]; i += 1; break;
        case 8: c.beginPath(); break;
        case 9: c.moveTo(d[i], d[i + 1]); i += 2; break;
        case 10: c.lineTo(d[i], d[i + 1]); i += 2; break;
        case 11: c.quadraticCurveTo(d[i], d[i + 1], d[i + 2], d[i + 3]); i += 4; break;
        case 12: c.bezierCurveTo(d[i], d[i + 1], d[i + 2], d[i + 3], d[i + 4], d[i + 5]); i += 6; break;
        case 13: c.ellipse(d[i], d[i + 1], Math.abs(d[i + 2]), Math.abs(d[i + 3]), d[i + 4], 0, 2 * Math.PI); i += 5; break;
        case 14: c.arc(d[i], d[i + 1], d[i + 2], d[i + 3], d[i + 4]); i += 5; break;
        case 15: c.closePath(); break;
        case 16: c.clip(); break;
        case 17: c.fillStyle = ink(i); c.fill(); i += 4; break;
        case 21: c.strokeStyle = ink(i); c.lineWidth = d[i + 4]; i += 5; break;
        case 22: c.stroke(); break;
        case 23: c.strokeStyle = ink(i); c.lineWidth = d[i + 4]; c.stroke(); i += 5; break;
        default: throw new Error(`Hemo-chan: unknown command ${d[i - 1]}`);
      }
    }
    c.restore();
  }
}
