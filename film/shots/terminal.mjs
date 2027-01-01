// Films bvnc in kitty: node terminal.mjs FOLDER FRAMES. Writes FOLDER/0.png, 1.png, ... one for each picture of the film.
// kitty and bvnc are real and run on a screen of their own. The server and the desktop are the website's, in a browser;
// this passes their bytes on, and the desktop waits for each picture to be taken. Needs PLAYWRIGHT, ffmpeg, and TOOLS:
// a folder with xvnc.sh and xrun.sh, which start Xvnc and a program on it.
import { execFileSync, spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { createServer as web } from 'node:http';
import { existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = await import(join(process.env.PLAYWRIGHT ?? 'playwright-core', 'index.mjs'));
const root = fileURLToPath(new URL('../..', import.meta.url)), tools = process.env.TOOLS ?? join(root, '.tools');
const [out, frames] = [process.argv[2], +process.argv[3]], X = 73, VNC = 9, COMMAND = `bvnc localhost:${VNC}`, TYPED = 'hello from kitty';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), env = { ...process.env, LIBGL_ALWAYS_SOFTWARE: '1' };
const types = { '.js': 'text/javascript', '.wasm': 'application/wasm', '.ttf': 'font/ttf' };
const files = web((q, r) => {
  const path = normalize(new URL(q.url, 'http://x').pathname);
  if (path === '/') { r.writeHead(200, { 'content-type': 'text/html' }).end('<style>@font-face{font-family:Fredoka;font-weight:400 600;src:url(/f.ttf)}@font-face{font-family:"Plex Mono";src:url(/p.ttf)}</style>'); return; }
  const file = path === '/f.ttf' ? join(process.env.FONTS, 'fredoka-500.ttf') : path === '/p.ttf' ? join(process.env.FONTS, 'ibm-plex-mono-400.ttf') : join(root, path);
  if (!existsSync(file)) { r.writeHead(404).end(); return; }
  r.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
});
await new Promise((r) => files.listen(0, '127.0.0.1', r));
mkdirSync(out, { recursive: true });

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? '/usr/bin/chromium' }), page = await browser.newPage();
await page.goto(`http://127.0.0.1:${files.address().port}/`);
let socket = null, asked = 0;
await page.exposeFunction('toClient', (b) => { socket?.write(Buffer.from(b, 'base64')); });
await page.evaluate(async () => {
  const [{ Server }, { Desktop }] = await Promise.all([import('/site/server.js'), import('/site/desktop.js')]);
  await Promise.all(['500 20px Fredoka', '12px "Plex Mono"'].map((f) => document.fonts.load(f)));
  const desk = await Desktop.create({ scale: 1.1875, greeting: [], seed: 5 });
  desk.step(1); desk.draw();
  window.connect = () => { window.server = new Server(desk.canvas, 'hemo-pc'); server.onpointer = desk.onpointer; server.onkey = desk.onkey; server.onmessage = ({ data }) => { let s = ''; for (const b of new Uint8Array(data)) s += String.fromCharCode(b); window.toClient(btoa(s)); }; };
  window.take = (b) => server.send(Uint8Array.from(atob(b), (c) => c.charCodeAt(0)));
  window.step = () => {
    desk.step(1 / 60); desk.draw(); server.show();
  };
});
let queue = Promise.resolve();
const vnc = createServer((s) => {
  // Only bvnc. Other programs on a machine may try new ports.
  if (socket) { s.destroy(); return; }
  socket = s; s.setNoDelay(true); s.on('error', () => {});
  queue = queue.then(() => page.evaluate(() => window.connect()));
  s.on('data', (d) => { asked++; queue = queue.then(() => page.evaluate((b) => window.take(b), d.toString('base64'))); });
});

const run = (...a) => spawn(join(tools, a[0]), a.slice(1).map(String), { env, stdio: 'ignore' });
const x = (...a) => execFileSync(join(tools, 'xrun.sh'), [`${X}`, 'xdotool', ...a], { env, stdio: ['ignore', 'pipe', 'ignore'] });
const jobs = [run('xvnc.sh', X, '-geometry', '1240x800')];
try {
  await sleep(900);
  const pad = ['-o', 'window_padding_width=10', '-o', 'background=#140f24', '-o', 'foreground=#fff3ec', '-o', 'cursor=#ff93ae', '-o', 'font_size=22', '-o', 'cursor_blink_interval=0', '-o', 'cursor_shape=block', '-o', 'shell_integration=disabled'];
  jobs.push(run('xrun.sh', X, 'kitty', '--config', 'NONE', '-o', 'linux_display_server=x11', '-o', 'remember_window_size=no', '-o', 'initial_window_width=1240', '-o', 'initial_window_height=800', '-o', 'hide_window_decorations=yes', '-o', 'confirm_os_window_close=0', ...pad,
    'env', `PATH=${join(root, 'build')}:${process.env.PATH}`, 'PS1=$ ', 'bash', '--norc', '--noprofile'));
  await sleep(2500);
  x('mousemove', '1239', '799');
  let n = 0;
  const converts = [];
  const shoot = async () => {
    const ppm = join(out, `${n}.ppm`), png = join(out, `${n}.png`);
    execFileSync(join(root, 'target/release/examples/snapshot'), [`127.0.0.1:${5900 + X}`, ppm], { stdio: 'ignore' });
    converts.push(new Promise((r) => spawn('ffmpeg', ['-v', 'error', '-y', '-i', ppm, png]).on('close', () => { rmSync(ppm); r(); })));
    n++;
  };
  for (const c of COMMAND) { x('type', c); await sleep(40); await shoot(); await shoot(); await shoot(); }
  for (let i = 0; i < 27; i++) await shoot();
  await new Promise((r) => vnc.listen(5900 + VNC, '127.0.0.1', r));
  x('key', 'Return');
  for (let i = 0; !socket || asked < 5; i++) { if (i > 100) throw new Error('bvnc did not connect'); await sleep(50); }
  await sleep(500);
  while (n < frames) {
    // Real keys: kitty gives them to bvnc, and bvnc sends them to the server.
    const k = (n - 150) / 5;
    if (k >= 0 && k <= TYPED.length && Number.isInteger(k)) { if (k < TYPED.length) x('type', TYPED[k]); else x('key', 'Return'); await sleep(30); }
    await page.evaluate(() => window.step()); await sleep(75); await shoot();
  }
  await Promise.all(converts);
  console.log(`${n} pictures of kitty`);
} finally {
  for (const j of jobs.reverse()) j.kill();
  vnc.close(); files.close(); socket?.destroy(); await browser.close();
}
process.exit(0);
