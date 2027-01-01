// The computer at the other end: a small desktop where Hemo-chan lives. It is drawn on a canvas, 60 times a second,
// and only depends on time and input, so the film can play it one picture at a time.
import { Hemo } from './hemo.js';

export const SIZE = { width: 1024, height: 640 };
const HER = { x: 92, y: 118, size: 420 };
const FONT = '"Fredoka", ui-rounded, system-ui, sans-serif', MONO = '"Plex Mono", ui-monospace, Menlo, monospace';
const KEY = { 0xff0d: '\n', 0xff8d: '\n' };

export class Desktop {
  static async create(options) { return new Desktop(await Hemo.create(options?.seed), options); }

  /** `scale` makes a sharper screen of the same things. */
  constructor(hemo, { greeting = ['hi! i live here.', 'poke me, or type.'], scale = 1 } = {}) {
    this.hemo = hemo;
    this.scale = scale;
    this.canvas = Object.assign(document.createElement('canvas'), { width: SIZE.width * scale, height: SIZE.height * scale });
    this.c = this.canvas.getContext('2d', { alpha: false, willReadFrequently: true });
    this.now = 0;
    this.pointer = null; this.buttons = 0; this.seen = 0;
    this.lines = [...greeting]; this.typed = '';
    this.words = ''; this.said = -99;
    this.stars = Array.from({ length: 46 }, (_, i) => ({ x: (i * 619.3) % SIZE.width, y: (i * i * 37.7 + i * 91) % 500, r: 0.8 + (i * 7 % 5) * 0.3, p: i * 1.7 }));
  }

  /** Her words appear letter by letter, with her mouth moving. */
  say(words) { this.words = words; this.said = this.now; }

  onpointer = (x, y, buttons) => {
    x /= this.scale; y /= this.scale;
    if (!this.pointer || this.pointer.x !== x || this.pointer.y !== y) this.seen = this.now;
    this.pointer = { x, y };
    const hit = Math.hypot(x - HER.x - HER.size / 2, y - HER.y - HER.size * 0.55) < HER.size * 0.42;
    if (buttons & 1 && !(this.buttons & 1) && hit) { this.hemo.tap(); this.seen = this.now; this.onpoke?.(); }
    this.buttons = buttons;
  };

  onkey = (sym, down) => {
    if (!down) return;
    if (KEY[sym]) {
      const t = this.typed.trim();
      this.lines.push(`$ ${this.typed}`); this.typed = '';
      if (t) { this.say(t.length > 26 ? `${t.slice(0, 25)}…` : t); this.hemo.tap(); }
    } else if (sym === 0xff08) this.typed = this.typed.slice(0, -1);
    else if (sym >= 32 && sym < 127 || sym >= 160 && sym < 256) { if (this.typed.length < 30) this.typed += String.fromCharCode(sym); }
    this.lines = this.lines.slice(-9);
  };

  step(dt) {
    this.now += dt;
    const shown = (this.now - this.said) * 17, talking = this.words && shown < this.words.length;
    this.hemo.speak(talking ? 0.35 + 0.6 * Math.abs(Math.sin(this.now * 19)) : 0, 0.5 + 0.5 * Math.sin(this.now * 7));
    const p = this.pointer && this.now - this.seen < 5 ? this.pointer : null, k = 100 / HER.size;
    this.hemo.step(dt, p && { x: (p.x - HER.x - HER.size / 2) * k, y: (p.y - HER.y - HER.size * 0.55) * k });
  }

  draw() {
    const { c, now } = this, { width, height } = SIZE;
    c.setTransform(this.scale, 0, 0, this.scale, 0, 0);
    const sky = c.createLinearGradient(0, 0, 0, height);
    sky.addColorStop(0, '#1d1438'); sky.addColorStop(0.62, '#4a2350'); sky.addColorStop(1, '#8c3a5c');
    c.fillStyle = sky; c.fillRect(0, 0, width, height);
    for (const s of this.stars) {
      // Ten steps of brightness: what doesn't change isn't sent.
      c.fillStyle = `rgb(255 240 228 / ${0.25 + 0.07 * Math.round(5 + 5 * Math.sin(now * 0.7 + s.p))})`;
      c.beginPath(); c.arc(s.x, s.y, s.r, 0, 7); c.fill();
    }
    c.fillStyle = '#ffe9dc'; c.beginPath(); c.arc(884, 92, 46, 0, 7); c.fill();
    c.fillStyle = '#f6cfc4'; for (const [x, y, r] of [[868, 80, 9], [898, 106, 12], [900, 74, 5]]) { c.beginPath(); c.arc(x, y, r, 0, 7); c.fill(); }
    c.fillStyle = '#2b1738'; c.beginPath(); c.moveTo(0, 540); c.bezierCurveTo(200, 480, 380, 560, 560, 520); c.bezierCurveTo(760, 478, 880, 560, 1024, 510); c.lineTo(1024, 640); c.lineTo(0, 640); c.fill();

    this.hemo.draw(c, HER.x, HER.y, HER.size);
    const n = Math.floor((now - this.said) * 17);
    if (this.words && now - this.said < this.words.length / 17 + 2.6) this.#bubble(this.words.slice(0, n), this.words);
    this.#terminal();

    // The bar along the bottom.
    c.fillStyle = '#140d22'; c.fillRect(0, 604, width, 36);
    c.fillStyle = '#e85a58'; c.beginPath(); c.moveTo(26, 611); c.bezierCurveTo(36, 622, 36, 633, 26, 633); c.bezierCurveTo(16, 633, 16, 622, 26, 611); c.fill();
    c.fillStyle = '#fff3ec'; c.font = `500 15px ${FONT}`; c.textBaseline = 'middle'; c.textAlign = 'left'; c.fillText('hemo-pc', 46, 623);
    const s = Math.floor(now), pad = (v) => String(v).padStart(2, '0');
    c.textAlign = 'right'; c.fillText(`up ${pad(Math.floor(s / 60))}:${pad(s % 60)}`, width - 18, 623); c.textAlign = 'left';
  }

  #bubble(shown, all) {
    const { c } = this;
    c.font = `600 25px ${FONT}`; c.textBaseline = 'middle';
    // Beside her head, where she doesn't hop into it.
    const w = c.measureText(all).width + 44, x = 556, y = 128;
    c.fillStyle = '#fff3ec'; c.beginPath(); c.roundRect(x, y, w, 54, 27); c.fill();
    c.beginPath(); c.moveTo(x + 8, y + 18); c.lineTo(x - 20, y + 48); c.lineTo(x + 26, y + 46); c.fill();
    c.fillStyle = '#441d1c'; c.fillText(shown, x + 22, y + 28);
  }

  #terminal() {
    const { c } = this, x = 588, y = 196, w = 392, h = 300;
    c.fillStyle = '#140d22'; c.beginPath(); c.roundRect(x, y, w, h, 12); c.fill();
    c.fillStyle = '#3a2148'; c.beginPath(); c.roundRect(x, y, w, 32, [12, 12, 0, 0]); c.fill();
    ['#e85a58', '#ffc46b', '#9ff0d0'].forEach((ink, i) => { c.fillStyle = ink; c.beginPath(); c.arc(x + 20 + i * 20, y + 16, 5.5, 0, 7); c.fill(); });
    c.font = `15px ${MONO}`; c.textBaseline = 'alphabetic';
    const all = [...this.lines, `$ ${this.typed}${Math.floor(this.now * 2) % 2 ? '' : '▌'}`];
    all.slice(-10).forEach((line, i) => { c.fillStyle = line.startsWith('$') ? '#ffb0c0' : '#fff3ec'; c.fillText(line, x + 18, y + 60 + i * 24); });
  }
}
