// run.mjs FILE LIB [RUNS=1]  - replays FILE into LIB (novnc|blood) in Chromium, one JSON line per run.
// Env: ANGLE=gl-egl (default, the real GPU)|vulkan|...; GPU=0 turns the GPU off (software canvas); HEADED=1 with DISPLAY shows a window; CHROME=path.
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path'; import net from 'node:net'; import { spawn } from 'node:child_process'; import { createRequire } from 'node:module';
const ROOT = path.resolve(import.meta.dirname, '../..'), [file, lib, runs = '1'] = process.argv.slice(2);
if (!file || !['novnc', 'blood'].includes(lib)) { console.error('usage: run.mjs FILE novnc|blood [runs]'); process.exit(2); }
const PW = process.env.PLAYWRIGHT || '/home/calvin/projects/blood-state/bench/node_modules/playwright-core';
const CHROME = process.env.CHROME || '/home/calvin/projects/blood-state/.tools/browsers/chromium-1255/chrome-linux64/chrome';
const { chromium } = createRequire('/')(PW);
const fd = fs.openSync(file), hb = Buffer.alloc(4096); fs.readSync(fd, hb); fs.closeSync(fd);
const head = JSON.parse(hb.toString('utf8', 7, hb.indexOf(10, 7))), ref = path.resolve(file).replace(/\.rec$/, '.ref.rgbx');
const freePort = () => new Promise(r => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => r(p)); }); });
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };
const web = http.createServer((q, s) => {
  const p = path.normalize(path.join(ROOT, decodeURIComponent(new URL(q.url, 'http://x').pathname)));
  if (!p.startsWith(ROOT + '/') || !fs.existsSync(p) || !fs.statSync(p).isFile()) { s.writeHead(404).end(); return; }
  s.writeHead(200, { 'Content-Type': TYPES[path.extname(p)] || 'application/octet-stream', 'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp' });
  fs.createReadStream(p).pipe(s);
});
await new Promise(r => web.listen(0, '127.0.0.1', r));
const port = await freePort(), replay = spawn(`${ROOT}/bench/replay/target/release/replay`, [file, String(port), '--ws'], { stdio: ['ignore', 'ignore', 'pipe'] });
process.on('exit', () => replay.kill());
await new Promise((r, no) => { replay.stderr.on('data', d => String(d).includes(' on 127') ? r() : process.stderr.write(d)); replay.on('exit', () => no(Error('replay server stopped'))); });
const gpu = process.env.GPU !== '0';
const browser = await chromium.launch({ headless: !process.env.HEADED, executablePath: CHROME, args: gpu ? ['--ignore-gpu-blocklist', '--enable-gpu', ...([`--use-angle=${process.env.ANGLE || 'gl-egl'}`])] : ['--disable-gpu'] });
const cdp = await browser.newBrowserCDPSession(); let bad = 0;
const cpu = async () => (await cdp.send('SystemInfo.getProcessInfo')).processInfo.reduce((s, p) => s + p.cpuTime, 0) * 1000;
if (process.env.GPUINFO) { const i = await cdp.send('SystemInfo.getInfo'); console.error(browser.version(), i.gpu.devices[0], i.gpu.featureStatus); }
for (let i = 0; i < +runs; i++) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
  page.on('pageerror', e => console.error(e.message)); if (process.env.VERBOSE) page.on('console', m => console.error(m.text()));
  const refq = fs.existsSync(ref) ? '&ref=/' + path.relative(ROOT, ref) : '';
  await page.goto(`http://127.0.0.1:${web.address().port}/bench/browser/index.html?lib=${lib}&wait=1&url=${encodeURIComponent(`ws://127.0.0.1:${port}/`)}${refq}`);
  await page.waitForFunction('window.ready || window.result', null, { timeout: 30000 });
  const c0 = await cpu();
  const r = await page.evaluate(async () => { window.go?.(); while (!window.result) await new Promise(r => setTimeout(r, 20)); return window.result; });
  // All browser processes, from just before the connection until the picture is hashed; an upper bound, unlike the native harnesses.
  r.browser_cpu_ms = Math.round(await cpu() - c0); r.updates = head.updates; r.chromium = browser.version(); r.gpu = gpu;
  r.match = r.error ? false : r.hash == head.hash ? 'exact' : r.max_diff != null && r.max_diff <= 8 ? 'close' : false; if (!r.match) bad = 1;
  console.log(JSON.stringify(r)); await page.close();
}
await browser.close(); replay.kill(); process.exit(bad);
