// Records the film's pictures: node record.mjs OUT.mp4 RECORDED   or   node record.mjs --stills FOLDER RECORDED BEAT,BEAT,...
// RECORDED is a folder with `terminal`, from terminal.mjs, and `window`, from window.mjs.
// Needs PLAYWRIGHT (the folder of playwright-core), FONTS (fredoka-500.ttf, fredoka-700.ttf, ibm-plex-mono-400.ttf), ffmpeg and Chromium.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = await import(join(process.env.PLAYWRIGHT ?? 'playwright-core', 'index.mjs'));
const root = fileURLToPath(new URL('../..', import.meta.url)), args = process.argv.slice(2);
const stills = args[0] === '--stills' && args.shift(), [out, recorded, beats] = args;
const types = { '.js': 'text/javascript', '.html': 'text/html', '.wasm': 'application/wasm', '.png': 'image/png', '.ttf': 'font/ttf' };
const fonts = { 'fredoka-500.ttf': 'fredoka-500.ttf', 'fredoka-700.ttf': 'fredoka-700.ttf', 'plex.ttf': 'ibm-plex-mono-400.ttf' };
const web = createServer((q, r) => {
  const path = normalize(new URL(q.url, 'http://x').pathname), font = fonts[path.split('/').pop()];
  const file = font ? join(process.env.FONTS, font) : path.startsWith('/recorded/') ? join(recorded, path.slice(10)) : join(root, path);
  if (!existsSync(file) || !statSync(file).isFile()) { console.error(`asked for ${q.url}`); r.writeHead(404).end(); return; }
  r.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
});
await new Promise((r) => web.listen(0, '127.0.0.1', r));

async function open() {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? '/usr/bin/chromium' });
  const page = await (await browser.newContext({ viewport: { width: 960, height: 540 }, deviceScaleFactor: 2 })).newPage();
  page.on('pageerror', (e) => { console.error('page error:', e.message); process.exitCode = 1; });
  page.on('console', (m) => { if (m.type() === 'error') { console.error('console:', m.text()); process.exitCode = 1; } });
  await page.route('**/favicon.ico', (r) => r.fulfill({ status: 204 }));
  await page.goto(`http://127.0.0.1:${web.address().port}/film/shots/index.html`);
  await page.waitForFunction(() => window.ready);
  const count = (d) => (existsSync(join(recorded, d)) ? readdirSync(join(recorded, d)).length : 0);
  await page.evaluate((n) => { window.recorded = n; }, { terminal: count('terminal'), window: count('window/client') });
  return page;
}
/** Plays one shot and hands `take` each picture. A real mouse and real keys reach blood-vnc. */
async function play(name, take) {
  const page = await open();
  let down = false;
  await page.evaluate((s) => window.begin(s), name);
  const total = await page.evaluate(() => window.total());
  for (let f = 0; f < total; f++) {
    const input = await page.evaluate(() => window.frame());
    if (input?.x !== undefined) {
      await page.mouse.move(input.x, input.y);
      if (input.down !== down) { await page.mouse[input.down ? 'down' : 'up'](); down = input.down; }
      if (input.key) await page.keyboard.press(input.key === ' ' ? 'Space' : input.key);
      // blood-vnc sends the pointer at most every 16 ms.
      await page.waitForTimeout(18);
    }
    await page.evaluate(() => window.finish());
    if (await take(f, page) === false) break;
  }
  await page.context().browser().close();
}

const first = await open(), shots = await first.evaluate(() => window.shots);
await first.context().browser().close();
if (stills) {
  mkdirSync(out, { recursive: true });
  const want = beats.split(',').map(Number);
  await Promise.all(shots.map(async (s) => {
    const mine = want.filter((b) => b >= s.from && b < s.from + s.length).map((b) => [b, Math.round((b - s.from) * 30)]);
    if (!mine.length) return;
    await play(s.name, async (f, page) => {
      const b = mine.find((m) => m[1] === f);
      if (b) await page.screenshot({ path: join(out, `${String(b[0]).padStart(4, '0')}.png`), animations: 'allow' });
      return f < Math.max(...mine.map((m) => m[1]));
    });
  }));
} else {
  const dir = mkdtempSync(join(tmpdir(), 'film-shots-'));
  await Promise.all(shots.map(async (s, i) => {
    // Without colour subsampling, which would smear red on violet.
    const video = spawn('ffmpeg', ['-v', 'error', '-y', '-f', 'image2pipe', '-framerate', '60', '-c:v', 'png', '-i', '-', '-vf', 'scale=out_color_matrix=bt709:out_range=tv,format=yuv444p', '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '6', '-bf', '0', '-g', '30',
      '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-color_range', 'tv', '-video_track_timescale', '60000', join(dir, `${i}.mp4`)], { stdio: ['pipe', 'inherit', 'inherit'] });
    const done = new Promise((yes, no) => video.on('close', (code) => (code ? no(new Error(`ffmpeg: ${code}`)) : yes())));
    await play(s.name, async (f, page) => { if (!video.stdin.write(await page.screenshot({ animations: 'allow' }))) await new Promise((r) => video.stdin.once('drain', r)); });
    video.stdin.end();
    await done;
  }));
  writeFileSync(join(dir, 'list.txt'), shots.map((_, i) => `file '${i}.mp4'`).join('\n'));
  await new Promise((yes, no) => spawn('ffmpeg', ['-v', 'error', '-y', '-f', 'concat', '-i', join(dir, 'list.txt'), '-c', 'copy', out], { stdio: 'inherit' }).on('close', (c) => (c ? no(new Error('ffmpeg')) : yes())));
  rmSync(dir, { recursive: true });
}
web.close();
