// What scripts/publish-npm.sh runs.
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url)), out = join(root, 'dist/npm'), from = join(root, 'packages/web');
const ORG = 'grunewaldlabs', NAME = `@${ORG}/blood-vnc`, REPO = 'https://github.com/cgrunewald/blood-vnc', SITE = 'https://cgrunewald.github.io/blood-vnc/';
const args = process.argv.slice(2), publish = args.includes('--publish');
const version = args.find((a) => !a.startsWith('--'));
const stop = (why) => { console.error(`\nStopped: ${why}`); process.exit(1); };
const run = (cmd, a, options = {}) => execFileSync(cmd, a, { cwd: root, stdio: 'inherit', ...options });
const read = (cmd, a, options = {}) => { const r = spawnSync(cmd, a, { cwd: root, encoding: 'utf8', ...options }); return { ok: r.status === 0, text: (r.stdout ?? '').trim(), error: (r.stderr ?? '').trim() }; };
const step = (text) => console.log(`\n── ${text}`);

if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version ?? '')) stop('no valid version given. Usage: scripts/publish-npm.sh VERSION [--publish]');
const odd = args.filter((a) => a !== version && a !== '--publish');
if (odd.length) stop(`unknown arguments: ${odd.join(' ')}`);
/** npm quits when it finds no browser to open. With this it shows the link, for the login and for confirming a publish, and waits. */
const NO_BROWSER = '--browser=false';
/** A version such as 0.2.0-beta.1 must not become what `npm install` picks. */
const channel = version.includes('-') ? 'next' : 'latest';

if (publish) {
  step('Checking the repository and npm');
  if (read('git', ['status', '--porcelain']).text) stop('there are uncommitted changes. Commit or stash them before publishing.');
  run('git', ['fetch', '--quiet', 'origin', 'main']);
  if (!read('git', ['merge-base', '--is-ancestor', 'HEAD', 'origin/main']).ok) stop('this commit is not on origin/main yet. Push it first.');
  if (!read('npm', ['whoami']).ok) {
    console.log('Open this link to log in to npm. Publishing continues once you have logged in.');
    try { run('npm', ['login', NO_BROWSER]); } catch { stop('npm login failed. Run the command again to get a new link.'); }
  }
  const who = read('npm', ['whoami']).text;
  const members = read('npm', ['org', 'ls', ORG, who, '--json']);
  if (!members.ok) stop(`could not check whether ${who} is in the npm organisation ${ORG}: ${members.error}`);
  if (!members.text.includes(`"${who}"`)) stop(`${who} is not a member of the npm organisation ${ORG}.`);
  console.log(`Logged in as ${who}, a member of ${ORG}`);
}

step('Building');
rmSync(out, { recursive: true, force: true });
run('bash', ['packages/web/build.sh']);
const pack = join(out, 'web');
mkdirSync(pack, { recursive: true });
const files = ['rfb.js', 'rfb.d.ts', 'jpeg-worker.js', 'bv.wasm'];
for (const f of files) cpSync(join(from, f), join(pack, f));
cpSync(join(root, 'LICENSE'), join(pack, 'LICENSE'));
const description = 'A VNC client for the browser, with an API modelled on noVNC and a WebAssembly decoder written in Blood';
writeFileSync(join(pack, 'package.json'), `${JSON.stringify({
  name: NAME, version, description, license: 'MIT', type: 'module', main: './rfb.js', types: './rfb.d.ts',
  exports: { '.': { types: './rfb.d.ts', default: './rfb.js' }, './bv.wasm': './bv.wasm', './jpeg-worker.js': './jpeg-worker.js', './package.json': './package.json' },
  keywords: ['vnc', 'rfb', 'novnc', 'remote-desktop', 'webassembly', 'blood'],
  homepage: SITE, bugs: `${REPO}/issues`, repository: { type: 'git', url: `git+${REPO}.git`, directory: 'packages/web' }, publishConfig: { access: 'public' },
}, null, 2)}\n`);
writeFileSync(join(pack, 'README.md'), `# ${NAME}

${description}.

The API may change before version 1.0.

\`\`\`sh
npm install ${NAME}
\`\`\`

\`\`\`html
<div id="screen" style="width: 1024px; height: 640px"></div>
\`\`\`

\`\`\`js
import RFB from '${NAME}';

const rfb = new RFB(document.querySelector('#screen'), 'wss://example.org/vnc');
rfb.scaleViewport = true;
\`\`\`

If the server needs a password, pass \`{ credentials: { password: '...' } }\` as the third argument.

Given a URL, \`RFB\` connects over WebSocket. If your VNC server only accepts TCP, run [websockify](https://github.com/novnc/websockify) in front of it.

## Bundlers

With Vite, add this to your configuration so that the development server can find the WebAssembly file:

\`\`\`js
optimizeDeps: { exclude: ['${NAME}'] }
\`\`\`

If your bundler doesn't copy \`bv.wasm\` and \`jpeg-worker.js\`, copy them from this package to your public folder and set their URLs before you connect:

\`\`\`js
RFB.wasm = '/assets/bv.wasm';
RFB.jpegWorker = '/assets/jpeg-worker.js';
\`\`\`

## Compatibility

The API covers part of noVNC's \`RFB\` class. Check the [limitations](${REPO}#limitations) before you switch.

[Live demo](${SITE}) · [Documentation](${REPO}#readme) · MIT licence
`);
const [{ filename, integrity, size, files: packed }] = JSON.parse(run('npm', ['pack', '--json', '--pack-destination', out], { cwd: pack, stdio: ['ignore', 'pipe', 'inherit'] }));
const tarball = join(out, filename);
console.log(`${NAME}@${version}: ${packed.length} files, ${Math.round(size / 1024)} kB packed`);
for (const f of files) if (!packed.some((p) => p.path === f)) stop(`${f} is missing from the package`);

step('Testing the package in a new Vite app');
const app = mkdtempSync(join(tmpdir(), 'blood-vnc-npm-'));
try {
  const put = (name, text) => writeFileSync(join(app, name), text), here = { cwd: app };
  put('package.json', JSON.stringify({ private: true, type: 'module', dependencies: { [NAME]: `file:${tarball}` }, devDependencies: { vite: '8', typescript: '6.0.3', 'playwright-core': '1.66.1' } }));
  put('vite.config.js', `export default { optimizeDeps: { exclude: ['${NAME}'] } };\n`);
  put('index.html', '<!doctype html><link rel="icon" href="data:,"><div id="screen" style="width:640px;height:400px"></div><script type="module" src="/app.ts"></script>');
  cpSync(join(root, 'site/server.js'), join(app, 'server.js'));
  // The website's server sends the picture in Hextile. The JPEG workers are tried with one Tight rectangle that is a JPEG file.
  put('app.ts', `import RFB, { type RFBChannel } from '${NAME}';
// @ts-ignore: no types
import { Server } from './server.js';
const screen = document.createElement('canvas');
screen.width = 320; screen.height = 200;
const c = screen.getContext('2d')!;
c.fillStyle = '#e85a58'; c.fillRect(0, 0, 320, 200);
c.fillStyle = '#fff3ec'; c.fillRect(40, 30, 100, 90);
const server = new Server(screen, 'test');
const channel: RFBChannel = server;
const rfb = new RFB(document.querySelector('#screen')!, channel);
rfb.addEventListener('desktopname', (e) => { document.title = e.detail.name; });
rfb.addEventListener('disconnect', (e) => console.error('disconnected', e.detail.clean));
let workers = 0;
const Real = Worker;
window.Worker = class extends Real { constructor(u: string | URL, o?: WorkerOptions) { super(u, o); this.addEventListener('message', () => { workers++; }); } };
const pixel = (x: number, y: number) => Array.from(rfb.getImageData().data.slice((y * 320 + x) * 4, (y * 320 + x) * 4 + 3)).join();
const until = async (what: string, f: () => boolean) => { for (let i = 0; i < 200; i++) { if (f()) return; await new Promise((r) => setTimeout(r, 25)); } throw new Error(what); };
(async () => {
  await until('the first Hextile frame did not show the expected colours', () => document.title === 'test' && pixel(5, 5) === '232,90,88' && pixel(60, 60) === '255,243,236');
  c.fillStyle = '#2060c0'; c.fillRect(0, 0, 320, 200);
  const blob: Blob = await new Promise((r) => screen.toBlob((b) => r(b!), 'image/jpeg', 0.9));
  const jpeg = new Uint8Array(await blob.arrayBuffer()), n = jpeg.length;
  const head = [0, 0, 0, 1, 0, 0, 0, 0, 1, 64, 0, 200, 0, 0, 0, 7, 0x90, n & 127 | 128, n >> 7 & 127 | 128, n >> 14];
  channel.onmessage!({ data: Uint8Array.from([...head, ...jpeg]).buffer });
  await until('the JPEG frame did not show the expected colours', () => { const [r, g, b] = pixel(60, 60).split(',').map(Number); return Math.abs(r - 32) < 5 && Math.abs(g - 96) < 5 && Math.abs(b - 192) < 5; });
  (window as any).result = { workers };
})().catch((e) => { (window as any).result = { error: e.message }; });
`);
  put('tsconfig.json', JSON.stringify({ compilerOptions: { target: 'ES2022', module: 'NodeNext', moduleResolution: 'NodeNext', strict: true, noEmit: true, types: [], lib: ['ES2023', 'DOM', 'DOM.Iterable'] }, include: ['app.ts'] }));
  run('npm', ['install', '--silent', '--no-audit', '--no-fund'], here);
  run('npx', ['tsc'], here); console.log('TypeScript: the test app compiles');
  run('npx', ['vite', 'build', '--logLevel', 'warn', '--target', 'esnext'], here);
  const { chromium } = await import(join(app, 'node_modules/playwright-core/index.mjs'));
  const { createServer, preview } = await import(join(app, 'node_modules/vite/dist/node/index.js'));
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? '/usr/bin/chromium' });
  try {
    for (const [name, start] of [['built app', () => preview({ root: app, logLevel: 'error', preview: { port: 0 } })], ['development server', async () => (await createServer({ root: app, logLevel: 'error', server: { port: 0 } })).listen()]]) {
      const server = await start(), page = await browser.newPage(), errors = [];
      page.on('pageerror', (e) => errors.push(e.message));
      page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
      await page.goto(server.resolvedUrls.local[0]);
      let result;
      try { result = await (await page.waitForFunction(() => window.result, null, { timeout: 15_000 })).jsonValue(); } catch (e) { result = { error: `no result from the test page: ${e.message}` }; }
      if (result.error || errors.length) throw new Error(`${name}: ${[result.error, ...errors].filter(Boolean).join('\n')}`);
      if (!result.workers) throw new Error(`${name}: the JPEG frame was not decoded in a worker`);
      console.log(`Vite, ${name}: connected, drew a Hextile frame, and decoded a JPEG frame in a worker`);
      await page.close(); await server.close();
    }
  } finally { await browser.close(); }
} catch (e) { stop(e.message); } finally { rmSync(app, { recursive: true, force: true }); }

if (!publish) {
  console.log(`\nThe package is in dist/npm. To publish it: scripts/publish-npm.sh ${version} --publish`);
  process.exit(0);
}
step(`Publishing ${version} as ${channel}`);
const there = read('npm', ['view', `${NAME}@${version}`, 'dist.integrity']);
if (there.text === integrity) { console.log(`${NAME}@${version} is already published with the same contents`); process.exit(0); }
if (there.text) stop(`${NAME}@${version} is already published with different contents. Choose a new version.`);
if (!there.ok && !there.error.includes('E404')) stop(`could not look up ${NAME} on npm: ${there.error}`);
try { run('npm', ['publish', tarball, '--access', 'public', '--tag', channel, NO_BROWSER]); }
catch { stop(`publishing ${NAME}@${version} failed. See npm's error above.`); }
console.log(`\nPublished: https://www.npmjs.com/package/${NAME}\nTo tag this commit: git tag v${version} && git push origin v${version}`);
