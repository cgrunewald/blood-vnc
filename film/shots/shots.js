// The film's pictures, one shot at a time and one frame at a time: window.begin(name), then window.frame() for each.
// Windows show blood-vnc: its RFB class, connected to the server and the desktop of the website. Beside them Hemo-chan is drawn directly.
import RFB from '/packages/web/rfb.js';
import { Server } from '/site/server.js';
import { Desktop } from '/site/desktop.js';
import { Hemo } from '/site/hemo.js';

const $ = (s) => document.querySelector(s), stage = $('#stage'), mouse = $('#mouse');
const sky = $('#sky').getContext('2d'), front = $('#her').getContext('2d');
for (const c of [sky, front]) { c.canvas.width = 1920; c.canvas.height = 1080; }
const ease = (u) => { u = Math.min(1, Math.max(0, u)); return 1 - (1 - u) ** 4; };
const soft = (u) => { u = Math.min(1, Math.max(0, u)); return u * u * (3 - 2 * u); };
const BEAT = 30;

let shot, n, global, desk, server, hemo, start;
const connected = (rfb) => new Promise((yes, no) => { rfb.addEventListener('connect', yes); rfb.addEventListener('disconnect', () => no(new Error('disconnected'))); });
const painted = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

/** A window with blood-vnc in it. */
async function remote(x, y, w, title, before = 0) {
  const h = w * 640 / 1024 + 28, win = document.createElement('div');
  win.className = 'win';
  Object.assign(win.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
  win.innerHTML = `<div class="bar"><i></i><i></i><i></i><span>${title}</span></div><div class="screen"></div>`;
  stage.append(win);
  desk = await Desktop.create({ scale: 1.5, greeting: [] });
  for (let i = 0; i < before * 60; i++) desk.step(1 / 60);
  server = new Server(desk.canvas, 'hemo-pc');
  server.onpointer = desk.onpointer; server.onkey = desk.onkey;
  const rfb = new RFB(win.querySelector('.screen'), server);
  rfb.scaleViewport = true;
  await connected(rfb);
  rfb.focus();
  desk.draw(); server.show();
  return win;
}
function card(x, y, w, h, title, text) {
  const win = document.createElement('div');
  win.className = 'win';
  Object.assign(win.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
  win.innerHTML = `<div class="bar"><i></i><i></i><i></i><span>${title}</span></div><pre>${text}</pre>`;
  stage.append(win);
  return win;
}
const rise = (el, at, from = 60) => { const u = ease((n - at) / 24); el.style.opacity = Math.min(1, Math.max(0, (n - at) / 8)); el.style.transform = `translateY(${(1 - u) * from}px)`; };
/** Where the pointer is: [beat, x, y], with a glide to each. */
function pointer(path, clicks = []) {
  const t = n / BEAT; let [, x, y] = path[0];
  for (let i = 1; i < path.length; i++) { const [b0, x0, y0] = path[i - 1], [b1, x1, y1] = path[i]; if (t >= b0) { const u = soft((t - b0) / (b1 - b0)); x = x0 + (x1 - x0) * u; y = y0 + (y1 - y0) * u; } }
  const press = clicks.some((b) => t >= b && t < b + 0.2);
  mouse.style.transform = `translate(${x - 3}px, ${y - 2}px) scale(${press ? 0.82 : 1})`;
  return { x, y, down: press };
}
/** Hemo-chan outside of any window. Her feet stand at `y`. */
function her(x, y, size, look = null) { hemo.step(1 / 60, look); hemo.draw(front, (x - size / 2) * 2, (y - size * 0.95) * 2, size * 2); }
const RUST = `<b>let mut</b> vnc = Connection::<s>open</s>(
    <s>"hemo-pc:5900"</s>, Options::default())?;

<b>loop</b> {
    <b>for</b> event <b>in</b> vnc.<s>wait</s>()? {
        <b>if let</b> Event::Frame = event {
            <s>draw</s>(vnc.client.<s>pixels</s>());
        }
    }
}`;
const BLOOD = `<b>let</b> s = bv.Session.<s>new</s>(bv.Options {})

<u>// Decode what the server sent</u>
s.<s>feed</s>(received, <b>mut</b> framebuffer)

<u>// Send the replies</u>
std.sys.Net.<s>send</s>(socket, s.out)?
s.out.<s>clear</s>()`;

// Shots: `length` in beats; `setup`, then `each` frame. A shot may return where the real mouse should be, and keys to type.
const SHOTS = {
  title: { from: 0, length: 8, setup() { hemo.step(3); },
    each() { if (n === 2 || n === 4 * BEAT - 8) hemo.tap(); her(210, 470, 360, { x: 60, y: -5 }); } },
  browser: { from: 8, length: 16, async setup() { this.win = await remote(330, 76, 600, 'https://example.org/desk', 15.5); },
    each() {
      rise(this.win, 0);
      const text = 'hello from Chromium', k = (n - 6 * BEAT) / 5, key = Number.isInteger(k) && k >= 0 && k <= text.length ? (text[k] ?? 'Enter') : null;
      return { ...pointer([[1, 940, 440], [3.6, 530, 300], [4.6, 530, 300], [6, 640, 440], [16, 650, 446]], [4.2]), key };
    } },
  terminal: { from: 24, length: 16, setup() { this.win = document.createElement('div'); this.win.className = 'win'; Object.assign(this.win.style, { left: '30px', top: '66px', width: '620px', height: '428px' });
      this.win.innerHTML = '<div class="bar"><i></i><i></i><i></i><span>kitty</span></div><div class="screen"><img></div>'; stage.append(this.win); },
    async each() { rise(this.win, 0); const img = this.win.querySelector('img'); img.src = `/recorded/terminal/${Math.min(n, window.recorded.terminal - 1)}.png`; await img.decode(); } },
  // Recorded by window.mjs: the whole desktop, and the one window that a client sees. The pointer is where the client's was.
  server: { from: 40, length: 16, async setup() {
      const pane = (x, w, h, title) => { const d = document.createElement('div'); d.className = 'win'; Object.assign(d.style, { left: `${x}px`, top: '116px', width: `${w}px`, height: `${h + 28}px` }); d.innerHTML = `<div class="bar"><i></i><i></i><i></i><span>${title}</span></div><div class="screen"><img></div>`; stage.append(d); return d; };
      const size = await (await fetch('/recorded/window/size.json')).json();
      this.k = 384 / size.width; this.a = pane(30, 490, 313.6, 'The whole desktop'); this.b = pane(546, 384, size.height * this.k, 'What the VNC client sees'); },
    async each() {
      rise(this.a, 0); rise(this.b, 10);
      await Promise.all([[this.a, 'desk'], [this.b, 'client']].map(([d, f]) => { const img = d.querySelector('img'); img.src = `/recorded/window/${f}/${Math.min(n, window.recorded.window - 1)}.png`; return img.decode(); }));
      const x = 546 + 300 * this.k, y = 144 + 225 * this.k; pointer([[5.5, 900, 500], [6.9, x, y], [8, x, y], [9.2, x + 90, y + 70]], [7.2]); mouse.toggleAttribute('hidden', n < 5.5 * BEAT);
    } },
  rust: { from: 56, length: 8, setup() { this.a = card(44, 126, 600, 364, 'main.rs', RUST); hemo.step(3); },
    each() { rise(this.a, 0); her(800, 492, 270, { x: -60, y: 0 }); } },
  blood: { from: 64, length: 8, setup() { this.a = card(44, 126, 600, 364, 'main.blood', BLOOD); hemo.step(4); },
    each() { rise(this.a, 0); her(800, 492, 270, { x: -60, y: 0 }); } },
  numbers: { from: 72, length: 16, setup() { hemo.step(4); },
    each() { if ([2, 6, 10].some((b) => n === b * BEAT - 8)) hemo.tap(); her(820, 500, 250, { x: -60, y: 0 }); } },
  end: { from: 88, length: 8, setup() { hemo.step(3); },
    each() { hemo.sing((n + 4) / BEAT, 1); her(480, 300, 270); } },
};
window.shots = Object.entries(SHOTS).map(([name, s]) => ({ name, from: s.from, length: s.length }));

function backdrop(t) {
  const c = sky; c.setTransform(2, 0, 0, 2, 0, 0);
  const g = c.createRadialGradient(480, 300, 60, 480, 300, 640);
  g.addColorStop(0, '#3a1f4c'); g.addColorStop(1, '#140f24');
  c.fillStyle = g; c.fillRect(0, 0, 960, 540);
  for (let i = 0; i < 90; i++) {
    const x = ((i * 619.3 - t * (2 + i % 4)) % 980 + 980) % 980 - 10, y = (i * i * 17.7 + i * 91) % 540;
    c.globalAlpha = 0.25 + 0.3 * (1 + Math.sin(t * 1.3 + i * 1.7)); c.fillStyle = i % 9 ? '#fff0e4' : '#ff93ae'; c.beginPath(); c.arc(x, y, 0.6 + (i * 7 % 5) * 0.28, 0, 7); c.fill();
  }
  c.globalAlpha = 1;
}

window.begin = async (name) => {
  await Promise.all(['500 20px Fredoka', '700 20px Fredoka', '12px "Plex Mono"'].map((f) => document.fonts.load(f)));
  shot = SHOTS[name]; n = 0; hemo = await Hemo.create(11);
  await shot.setup();
};
window.total = () => shot.length * BEAT;
/** Plays frame n up to where the mouse and the keys are needed; window.finish() then shows it. */
window.frame = async () => {
  backdrop((shot.from * BEAT + n) / 60);
  front.clearRect(0, 0, 1920, 1080);
  const input = await shot.each();
  if (input?.x !== undefined) mouse.removeAttribute('hidden');
  return input ?? null;
};
window.finish = async () => {
  if (server) { desk.step(1 / 60); desk.draw(); server.show(); }
  n++;
  await painted();
};
window.ready = true;
