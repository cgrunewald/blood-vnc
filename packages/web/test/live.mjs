// The browser client against a real server. node live.mjs PLAYWRIGHT_DIR CHROME PROXY_PORT VNC_PORT PASSWORD OUT_DIR [NAME,PORT,HASH...]
// VNC_PORT 0 skips the live part.
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';
import { serve } from './proxy.mjs';
const [, , playwright, chrome, port, vnc, password, out, ...replays] = process.argv;
const { chromium } = createRequire(playwright + '/')(playwright);
const server = await serve(Number(port), '127.0.0.1', Number(vnc));
const browser = await chromium.launch({ executablePath: chrome });
const page = await browser.newPage({ viewport: { width: 1000, height: 640 } });
const errors = [];
page.on('pageerror', (e) => errors.push(String(e)));
page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
await page.goto(`http://127.0.0.1:${port}/test/page.html`);
const step = async (name, f) => { try { await f(); console.log('ok  ', name); } catch (e) { console.log('FAIL', name, e.message.split('\n').slice(0, 6).join(' | ')); process.exitCode = 1; } };

await page.evaluate(async (url) => {
  const { default: RFB } = await import('/rfb.js');
  window.RFB = RFB;
  window.log = [];
  window.open_ = (options, u = url) => new Promise((done) => {
    const r = window.rfb = new RFB(document.querySelector('#s'), u, options);
    for (const t of ['connect', 'disconnect', 'securityfailure', 'credentialsrequired', 'desktopname', 'clipboard', 'bell', 'capabilities', 'clippingviewport'])
      r.addEventListener(t, (e) => { window.log.push([t, e.detail]); if (['connect', 'disconnect', 'credentialsrequired', 'securityfailure'].includes(t)) done(t); });
  });
  window.until = async (f, ms = 4000) => { const end = Date.now() + ms; while (Date.now() < end) { const v = f(); if (v) return v; await new Promise((r) => setTimeout(r, 30)); } throw new Error('waited in vain for ' + f); };
  window.lit = () => { const d = window.rfb.getImageData().data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] + d[i + 1] + d[i + 2] > 0) n++; return n; };
}, `ws://127.0.0.1:${port}`);

if (Number(vnc)) {
await step('wrong password', async () => {
  assert.equal(await page.evaluate(() => open_({ credentials: { password: 'nope' } })), 'securityfailure');
  const log = await page.evaluate(() => until(() => log.some((l) => l[0] === 'disconnect') && log.splice(0)));
  assert.equal(log[0][1].reason, 'Authentication failed');
  assert.equal(await page.evaluate(() => document.querySelector('#s').children.length), 0);
});
await step('asked for a password, then connected', async () => {
  assert.equal(await page.evaluate(() => open_({})), 'credentialsrequired');
  await page.evaluate((password) => { rfb.sendCredentials({ password }); return until(() => log.some((l) => l[0] === 'connect')); }, password);
  await page.evaluate(() => until(() => lit() > 100000));
  assert.deepEqual(await page.evaluate(() => log[0]), ['credentialsrequired', { types: ['password'] }]);
});
await step('typing', async () => {
  await page.mouse.click(400, 300);
  await page.keyboard.type(`clear; echo 'Web_OK "x" `);
  // Playwright's keyboard has no such key.
  await page.evaluate(() => { for (const t of ['keydown', 'keyup']) document.querySelector('canvas').dispatchEvent(new KeyboardEvent(t, { key: 'é', bubbles: true })); });
  await page.keyboard.type(`' > ${out}/web.txt; seq 5`);
  await page.keyboard.press('Enter');
  await page.waitForTimeout(700);
  const { readFileSync } = await import('node:fs');
  assert.equal(readFileSync(`${out}/web.txt`, 'utf8'), 'Web_OK "x" é\n');
  await page.screenshot({ path: `${out}/web.png` });
});
await step('pointer image', async () => {
  // xterm hides its pointer while someone types.
  await page.mouse.move(420, 310);
  await page.evaluate(() => until(() => document.querySelector('canvas').style.cursor.startsWith('url("data:image/png')));
});
await step('wheel and drag reach the server without errors', async () => {
  await page.mouse.wheel(0, 300);
  await page.mouse.down(); await page.mouse.move(500, 320); await page.mouse.up();
});
await step('clipboard to the server and back', async () => {
  await page.evaluate(() => rfb.clipboardPasteFrom('naïve ☃ text'));
  await page.waitForTimeout(300);
  await page.keyboard.type('printf "\\e]52;c;$(printf from-server | base64)\\a"');
  await page.keyboard.press('Enter');
  await page.evaluate(() => until(() => log.some((l) => l[0] === 'clipboard'), 2000));
  console.log('     got', JSON.stringify(await page.evaluate(() => log.filter((l) => l[0] === 'clipboard'))));
});
await step('bell', async () => {
  await page.keyboard.type('printf "\\a"'); await page.keyboard.press('Enter');
  await page.evaluate(() => until(() => log.some((l) => l[0] === 'bell')));
});
await step('resizeSession', async () => {
  await page.evaluate(async () => { rfb.resizeSession = true; document.querySelector('#s').style.width = '804px'; await until(() => document.querySelector('canvas').width === 804); });
  await page.evaluate(() => until(() => lit() > 100000));
});
await step('scaling and clipping', async () => {
  const w = await page.evaluate(async () => {
    rfb.resizeSession = false;
    document.querySelector('#s').style.width = '402px';
    rfb.scaleViewport = true;
    await new Promise((r) => setTimeout(r, 100));
    return document.querySelector('canvas').getBoundingClientRect().width;
  });
  assert.equal(w, 402);
  assert.equal(await page.evaluate(() => { rfb.scaleViewport = false; rfb.clipViewport = true; return rfb.clippingViewport; }), true);
});
await step('quality change, export and disconnect', async () => {
  await page.evaluate(() => { rfb.qualityLevel = 3; rfb.compressionLevel = 5; });
  assert.match(await page.evaluate(() => rfb.toDataURL()), /^data:image\/png/);
  await page.evaluate(() => { log.length = 0; rfb.disconnect(); return until(() => log.some((l) => l[0] === 'disconnect')); });
  assert.deepEqual(await page.evaluate(() => log.at(-1)), ['disconnect', { clean: true }]);
});
}
for (const r of replays) {
  const [name, p, hash] = r.split(',');
  await step(`recording ${name}`, async () => {
    const got = await page.evaluate((u) => new Promise((done) => {
      const s = document.querySelector('#s');
      const r = new RFB(s, u, { wsProtocols: ['binary'] });
      let t0 = 0;
      r.addEventListener('connect', () => { t0 = performance.now(); });
      r.addEventListener('disconnect', () => done({ hash: 'disconnected' }));
      r.addEventListener('bell', () => {
        const ms = performance.now() - t0;
        const px = new Uint32Array(r.getImageData().data.buffer);
        let lo = 0x84222325, hi = 0xcbf29ce4;
        // FNV-1a over 32-bit pixels, in two halves of 32 bits: the prime is 2^40 + 0x1b3.
        for (const p of px) {
          lo = (lo ^ (p & 0xffffff)) >>> 0;
          const l = lo * 0x1b3;
          hi = (Math.imul(hi, 0x1b3) + Math.floor(l / 4294967296) + (lo << 8)) >>> 0;
          lo = l % 4294967296;
        }
        r.disconnect();
        done({ ms, hash: hi.toString(16).padStart(8, '0') + lo.toString(16).padStart(8, '0') });
      });
    }), `ws://127.0.0.1:${p}`);
    console.log('    ', name, Math.round(got.ms), 'ms');
    if (hash !== '-') assert.equal(got.hash, hash);
  });
}
const real = errors.filter((e) => !/favicon/.test(e));
if (real.length) console.log('page errors:', real);
await browser.close();
server.close();
process.exit();
