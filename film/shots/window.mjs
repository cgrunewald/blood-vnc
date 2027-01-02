// Films bvnc-serve sharing one window: node window.mjs FOLDER FRAMES. Writes FOLDER/desk/0.png, ... (the whole desktop) and
// FOLDER/client/0.png, ... (what a client sees), one of each for each picture of the film, and FOLDER/size.json.
// Everything is real: two GTK windows on an X server of their own, bvnc-serve, and blood-vnc's browser client, whose mouse
// and keys reach the window through VNC. Only the move of the second window is scripted. Needs what terminal.mjs needs,
// Python with GTK 3, and a built bvnc-serve.
import { execFileSync, spawn } from 'node:child_process';
import { createServer as web } from 'node:http';
import { connect } from 'node:net';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = await import(join(process.env.PLAYWRIGHT ?? 'playwright-core', 'index.mjs'));
const root = fileURLToPath(new URL('../..', import.meta.url)), tools = process.env.TOOLS ?? join(root, '.tools');
const [out, frames] = [process.argv[2], +process.argv[3]], X = 74, BEAT = 30, TYPED = 'strawberries';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// The film's typeface, for GTK.
const conf = mkdtempSync(join(tmpdir(), 'film-fonts-'));
writeFileSync(join(conf, 'fonts.conf'), `<fontconfig><dir>${process.env.FONTS}</dir><cachedir>${conf}</cachedir></fontconfig>`);
const env = { ...process.env, FONTCONFIG_FILE: join(conf, 'fonts.conf'), DISPLAY: `:${X}`, GDK_BACKEND: 'x11', NO_AT_BRIDGE: '1' };
delete env.WAYLAND_DISPLAY; delete env.BVNC_PASSWORD;
const types = { '.js': 'text/javascript', '.wasm': 'application/wasm' };
const files = web((q, r) => {
  const path = normalize(new URL(q.url, 'http://x').pathname), file = join(root, path);
  if (path === '/') { r.writeHead(200, { 'content-type': 'text/html' }).end('<body style="margin:0"><div id="s" style="width:100vw;height:100vh"></div>'); return; }
  if (!existsSync(file)) { r.writeHead(404).end(); return; }
  r.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
});
await new Promise((r) => files.listen(0, '127.0.0.1', r));
for (const d of ['desk', 'client']) mkdirSync(join(out, d), { recursive: true });

const jobs = [], start = (cmd, args, stdio = 'ignore') => { const j = spawn(cmd, args.map(String), { env, stdio }); jobs.push(j); return j; };
const x = (...a) => execFileSync(join(tools, 'xrun.sh'), [`${X}`, 'xdotool', ...a.map(String)], { env }).toString().trim();
let browser, socket;
try {
  start(join(tools, 'xvnc.sh'), [X, '-geometry', '1000x640']);
  await sleep(900);
  execFileSync(join(tools, 'xrun.sh'), [`${X}`, 'xsetroot', '-solid', '#33204a', '-cursor_name', 'left_ptr'], { env });
  x('mousemove', 999, 639);
  start('/usr/bin/python3', [join(root, 'film/shots/app.py'), 'notes', 40, 60, 560, 440]);
  await sleep(900);
  start('/usr/bin/python3', [join(root, 'film/shots/app.py'), 'inbox', 560, 130, 420, 440]);
  await sleep(900);
  const inbox = x('search', '--name', '^Inbox$').split('\n').pop();
  const serve = start(join(root, 'target/release/bvnc-serve'), ['--window', 'Notes', '--listen', '127.0.0.1:0'], ['ignore', 'pipe', 'inherit']);
  const port = await new Promise((yes, no) => { serve.stdout.once('data', (d) => yes(+/:(\d+)\t/.exec(d)[1])); serve.once('exit', () => no(new Error('bvnc-serve stopped'))); });

  browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? '/usr/bin/chromium' });
  const page = await browser.newPage({ viewport: { width: 640, height: 440 } });
  page.on('pageerror', (e) => { console.error(e.message); process.exitCode = 1; });
  await page.goto(`http://127.0.0.1:${files.address().port}/`);
  await page.exposeFunction('toServer', (b) => { socket.write(Buffer.from(b, 'base64')); });
  // blood-vnc takes anything like a WebSocket; this one goes through this program to bvnc-serve.
  await page.evaluate(async () => {
    const { default: RFB } = await import('/packages/web/rfb.js');
    window.wire = { readyState: 'open', binaryType: 'arraybuffer', protocol: '', close() {}, send(d) { let s = ''; for (const b of new Uint8Array(d.buffer ?? d, d.byteOffset ?? 0, d.byteLength)) s += String.fromCharCode(b); window.toServer(btoa(s)); } };
    window.got = (b) => wire.onmessage({ data: Uint8Array.from(atob(b), (c) => c.charCodeAt(0)).buffer });
    window.rfb = new RFB(document.querySelector('#s'), wire);
    rfb.addEventListener('connect', () => { window.up = true; });
  });
  let queue = Promise.resolve();
  socket = connect(port, '127.0.0.1'); socket.setNoDelay(true);
  socket.on('data', (d) => { queue = queue.then(() => page.evaluate((b) => window.got(b), d.toString('base64'))); });
  await page.waitForFunction(() => window.up, null, { timeout: 10000 });
  // The client's page becomes as large as the window, so that a pixel stays a pixel.
  const [width, height] = await page.evaluate(() => { const c = document.querySelector('#s canvas'); return [c.width, c.height]; });
  await page.setViewportSize({ width, height });
  await sleep(800);
  const size = await page.evaluate(() => { const c = document.querySelector('#s canvas').getBoundingClientRect(); return { x: c.x, y: c.y, width: c.width, height: c.height }; });
  writeFileSync(join(out, 'size.json'), JSON.stringify(size));

  const converts = [];
  for (let n = 0; n < frames; n++) {
    const t = n / BEAT;
    let acted = false;
    // The second window slides over the shared one.
    if (t >= 2.5 && t <= 4.5) { const u = (t - 2.5) / 2, s = u * u * (3 - 2 * u); x('windowmove', inbox, Math.round(560 - 340 * s), Math.round(130 - 20 * s)); acted = true; }
    // The client clicks at the end of the last line and types.
    const at = [size.x + 300, size.y + 225];
    if (n === Math.round(7.2 * BEAT)) { await page.mouse.move(...at); await sleep(40); await page.mouse.down(); acted = true; }
    if (n === Math.round(7.4 * BEAT)) { await page.mouse.up(); acted = true; }
    const k = (n - 8.5 * BEAT) / 6;
    if (Number.isInteger(k) && k >= 0 && k < TYPED.length) { await page.keyboard.press(TYPED[k]); acted = true; }
    await sleep(acted ? 180 : 20);
    const ppm = join(out, `${n}.ppm`);
    await Promise.all([
      page.screenshot({ path: join(out, 'client', `${n}.png`), clip: size }),
      new Promise((yes, no) => spawn(join(root, 'target/release/examples/snapshot'), [`127.0.0.1:${5900 + X}`, ppm], { stdio: 'ignore' }).on('close', (c) => (c ? no(new Error('snapshot')) : yes()))),
    ]);
    converts.push(new Promise((r) => spawn('ffmpeg', ['-v', 'error', '-y', '-i', ppm, join(out, 'desk', `${n}.png`)]).on('close', () => { rmSync(ppm); r(); })));
  }
  await Promise.all(converts);
  console.log(`${frames} pictures of bvnc-serve`);
} finally {
  socket?.destroy(); await browser?.close();
  for (const j of jobs.reverse()) j.kill();
  files.close(); rmSync(conf, { recursive: true });
}
process.exit();
