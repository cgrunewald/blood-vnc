// A VNC client for the browser with the interface that noVNC documents: `new RFB(target, urlOrChannel, options)`.
// The protocol and all decoding are in bv.wasm (written in Blood); this file has the socket, the canvas and the input.

const POWER = 2, RESIZE = 1, SHUTDOWN = 2, REBOOT = 3, RESET = 4;
const MOVE_MS = 16, WHEEL_STEP = 50, LONG_PRESS_MS = 700;
const EVENT = { connected: 1, resize: 2, frame: 3, bell: 4, clipboard: 5, cursor: 6, name: 7, credentials: 8, refused: 9, failed: 10, abilities: 11 };

// XT scan codes by KeyboardEvent.code; 0xe0-prefixed ones have bit 7 set.
const SCAN = {};
const scan = (first, names) => names.split(' ').forEach((n, i) => { SCAN[n] = first + i; });
scan(0x01, 'Escape Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace Tab');
scan(0x10, 'KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter ControlLeft');
scan(0x1e, 'KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backquote ShiftLeft Backslash');
scan(0x2c, 'KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight NumpadMultiply AltLeft Space CapsLock');
scan(0x3b, 'F1 F2 F3 F4 F5 F6 F7 F8 F9 F10');
scan(0x46, 'ScrollLock Numpad7 Numpad8 Numpad9 NumpadSubtract Numpad4 Numpad5 Numpad6 NumpadAdd Numpad1 Numpad2 Numpad3 Numpad0 NumpadDecimal');
Object.assign(SCAN, {
  NumLock: 0x45, IntlBackslash: 0x56, F11: 0x57, F12: 0x58, NumpadEqual: 0x59, KanaMode: 0x70, IntlRo: 0x73, Convert: 0x79,
  NonConvert: 0x7b, IntlYen: 0x7d, NumpadComma: 0x7e, NumpadEnter: 0x9c, ControlRight: 0x9d, NumpadDivide: 0xb5, PrintScreen: 0xb7,
  AltRight: 0xb8, Pause: 0xc6, Home: 0xc7, ArrowUp: 0xc8, PageUp: 0xc9, ArrowLeft: 0xcb, ArrowRight: 0xcd, End: 0xcf, ArrowDown: 0xd0,
  PageDown: 0xd1, Insert: 0xd2, Delete: 0xd3, MetaLeft: 0xdb, MetaRight: 0xdc, ContextMenu: 0xdd,
});

// Keysyms by KeyboardEvent.key; a pair is [left, right].
const KEYS = {
  Backspace: 0xff08, Tab: 0xff09, Enter: 0xff0d, Escape: 0xff1b, Delete: 0xffff, Home: 0xff50, ArrowLeft: 0xff51, ArrowUp: 0xff52,
  ArrowRight: 0xff53, ArrowDown: 0xff54, PageUp: 0xff55, PageDown: 0xff56, End: 0xff57, PrintScreen: 0xff61, Insert: 0xff63,
  ContextMenu: 0xff67, Pause: 0xff13, ScrollLock: 0xff14, NumLock: 0xff7f, CapsLock: 0xffe5, Clear: 0xff0b, AltGraph: 0xfe03,
  Shift: [0xffe1, 0xffe2], Control: [0xffe3, 0xffe4], Alt: [0xffe9, 0xffea], Meta: [0xffeb, 0xffec],
};
for (let i = 1; i <= 24; i++) KEYS['F' + i] = 0xffbd + i;
const PAD = {
  Enter: 0xff8d, Home: 0xff95, ArrowLeft: 0xff96, ArrowUp: 0xff97, ArrowRight: 0xff98, ArrowDown: 0xff99, PageUp: 0xff9a, PageDown: 0xff9b,
  End: 0xff9c, Clear: 0xff9d, Insert: 0xff9e, Delete: 0xff9f, '*': 0xffaa, '+': 0xffab, ',': 0xffac, '-': 0xffad, '.': 0xffae, '/': 0xffaf, '=': 0xffbd,
};
for (let i = 0; i <= 9; i++) PAD[i] = 0xffb0 + i;

const MAC = /^Mac|^iP/.test(globalThis.navigator?.platform ?? '');
const utf8 = new TextEncoder(), text8 = new TextDecoder();

/** Bytes of pixels worth a message to a worker, and below which none is started or woken. */
const SHARE = 262144, ALONE = 131072;

let compiled = null;
function compile() {
  compiled ??= (async () => {
    const answer = await fetch(RFB.wasm);
    if (!answer.ok) throw new Error(`bv.wasm: HTTP ${answer.status}`);
    // Works whatever type the web server gives the file.
    return WebAssembly.compile(await answer.arrayBuffer());
  })();
  compiled.catch(() => { compiled = null; });
  return compiled;
}

/** Workers that decode JPEG pictures. They start when there is enough to do for the first time. */
class Helpers {
  #module;
  #answer;
  #workers = null;
  /** Decodes here if workers can't run, for example because the page's policy forbids them. */
  #own = null;

  /** `answer` gets each worker's message. */
  constructor(module, answer) {
    this.#module = module;
    this.#answer = answer;
  }

  #start() {
    const n = Math.max(1, Math.min(6, (globalThis.navigator?.hardwareConcurrency ?? 2) - 1));
    this.#workers = [];
    try {
      for (let i = 0; i < n; i++) {
        const w = { worker: new Worker(RFB.jpegWorker), load: 0, jobs: [] };
        this.#workers.push(w);
        w.worker.onmessage = ({ data }) => {
          // Answers come in the order of the questions.
          w.jobs.shift();
          w.load -= data.pixels.length;
          this.#answer(data);
        };
        w.worker.onerror = w.worker.onmessageerror = (e) => {
          e.preventDefault?.();
          this.#giveUp();
        };
        w.worker.postMessage(this.#module);
      }
    } catch { this.#giveUp(); }
  }

  #giveUp() {
    if (this.#own) return;
    const jobs = this.#workers.flatMap((w) => w.jobs);
    this.stop();
    this.#own = new Core(this.#module);
    this.#own.h = this.#own.e.bv_jpeg_new();
    for (const job of jobs) this.#alone(job);
  }

  #alone(job) { queueMicrotask(() => this.#answer(this.#own.decode(job))); }

  /** Shares out pictures: number, bytes, width and height of each, and their files one after another. */
  give(list, files) {
    if (!this.#workers) this.#start();
    let first = 0, from = 0, bytes = 0, size = 0;
    for (let i = 0; i < list.length; i += 4) {
      bytes += list[i + 1];
      size += list[i + 2] * list[i + 3] * 4;
      if (size < SHARE && i + 4 < list.length) continue;
      const job = { list: list.slice(first, i + 4), files: files.slice(from, from + bytes) };
      if (this.#own) this.#alone(job); else {
        const w = this.#workers.reduce((a, b) => (b.load < a.load ? b : a));
        w.load += size;
        w.jobs.push(job);
        w.worker.postMessage(job);
      }
      first = i + 4;
      from += bytes;
      bytes = size = 0;
    }
  }

  stop() {
    for (const { worker } of this.#workers ?? []) {
      worker.onmessage = worker.onerror = worker.onmessageerror = null;
      worker.terminate();
    }
    this.#workers = [];
  }
}

/** One connection's core: an instance of its own, so that one can't disturb another. */
class Core {
  constructor(module) {
    this.e = new WebAssembly.Instance(module, {}).exports;
    this.e.__wasm_call_ctors?.();
    this.small = this.alloc(4096);
    this.input = 0;
    this.inputSize = 0;
    this.held = 0;
    this.heldSize = 0;
    this.fb = 0;
    this.fbSize = 0;
    this.h = 0n;
  }

  alloc(n) {
    const p = this.e.blood_alloc(n, 16) >>> 0;
    if (p === 0) throw new Error('out of memory');
    return p;
  }

  bytes(p, n) { return new Uint8Array(this.e.memory.buffer, p, n); }
  words(p, n) { return new Uint32Array(this.e.memory.buffer, p, n); }

  /** Lends bytes to `f` as pointer and length. */
  lend(data, f) {
    const p = this.alloc(data.length + 1);
    this.bytes(p, data.length).set(data);
    try { return f(p, data.length); } finally {
      this.bytes(p, data.length).fill(0);
      this.e.blood_free(p, data.length + 1);
    }
  }

  feed(data) {
    if (data.length > this.inputSize) {
      if (this.input) this.e.blood_free(this.input, this.inputSize);
      this.inputSize = Math.max(data.length, 65536);
      this.input = this.alloc(this.inputSize);
    }
    this.bytes(this.input, data.length).set(data);
    return this.e.bv_feed(this.h, this.input, data.length, this.fb, this.fbSize);
  }

  /** Copies bytes into memory that is kept for it. */
  hold(data) {
    if (data.length > this.heldSize) {
      if (this.held) this.e.blood_free(this.held, this.heldSize);
      this.heldSize = data.length;
      this.held = this.alloc(this.heldSize);
    }
    this.bytes(this.held, data.length).set(data);
    return this.held;
  }

  /** What jpeg-worker.js does. `h` is a decoder here. */
  decode({ list, files }) {
    const parts = [], good = [];
    let from = 0;
    for (let i = 0; i < list.length; i += 4) {
      const [, bytes, width, height] = list.slice(i, i + 4);
      const size = width * height * 4, p = this.alloc(size + 1);
      good.push(this.lend(files.subarray(from, from + bytes), (f, n) => this.e.bv_jpeg_decode(this.h, f, n, width, height, p, size)) === 1);
      parts.push(this.bytes(p, size).slice());
      this.e.blood_free(p, size + 1);
      from += bytes;
    }
    const pixels = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let to = 0;
    for (const p of parts) {
      pixels.set(p, to);
      to += p.length;
    }
    return { list, good, pixels };
  }

  /** New JPEG pictures: number, bytes, width and height of each. */
  pictures() {
    const n = this.e.bv_pictures(this.h, this.small, 1024);
    return n ? Array.from(this.words(this.small, n * 4)) : [];
  }

  /** Their files. */
  files(size) {
    const p = this.alloc(size + 1);
    this.e.bv_pictures_take(this.h, p, size);
    const data = this.bytes(p, size).slice();
    this.e.blood_free(p, size + 1);
    return data;
  }

  get width() { return this.e.bv_width(this.h); }
  get height() { return this.e.bv_height(this.h); }

  /** Gives the core a framebuffer of the size it wants. Returns false if it had one. */
  fit() {
    const size = this.width * this.height * 4;
    if (size === this.fbSize) return false;
    if (this.fb) this.e.blood_free(this.fb, this.fbSize);
    this.fb = 0;
    this.fbSize = 0;
    this.fb = size ? this.alloc(size) : 0;
    this.fbSize = size;
    this.words(this.fb, size / 4).fill(0xff000000);
    return true;
  }

  event() {
    if (!this.e.bv_event(this.h, this.small, 6)) return null;
    const [kind, a, b, c, d, n] = this.words(this.small, 6);
    const p = this.alloc(n + 1);
    this.e.bv_event_text(this.h, p, n);
    const data = this.bytes(p, n).slice();
    this.e.blood_free(p, n + 1);
    return { kind, a, b, c, d, data };
  }
}

export default class RFB extends EventTarget {
  /** Where the compiled core is. Set it before the first connection if you move the file. */
  static wasm = new URL('./bv.wasm', import.meta.url);

  /** The script that decodes JPEG pictures beside the page. Set to null to do without. */
  static jpegWorker = new URL('./jpeg-worker.js', import.meta.url);

  #core = null;
  #helpers = null;
  /** Input that must wait for pictures. */
  #queue = [];
  /** Pixels that the helpers still owe. */
  #owed = 0;
  #channel;
  #early = [];
  #over = false;
  #ready = false;
  #clean = true;
  #options;
  #credentials;
  #target;
  #screen;
  #canvas;
  #context;
  #image = null;
  #paintId = 0;
  #observer;
  #resizeTimer = 0;
  #held = new Map();
  #buttons = 0;
  #at = { x: 0, y: 0 };
  #moveTimer = 0;
  #wheel = { x: 0, y: 0 };
  #touches = new Map();
  #gesture = null;
  #drag = null;
  #power = false;
  #clipping = false;
  #clip = false;
  #scale = false;
  #resizeSession = false;
  #quality = 6;
  #compression = 2;

  viewOnly = false;
  focusOnClick = true;
  dragViewport = false;

  constructor(target, urlOrChannel, options = {}) {
    super();
    if (!target) throw new Error('RFB needs a target element');
    if (!urlOrChannel) throw new Error('RFB needs a URL, a WebSocket or an RTCDataChannel');
    this.#target = target;
    this.#options = options;
    this.#credentials = { ...options.credentials };

    this.#screen = document.createElement('div');
    Object.assign(this.#screen.style, { display: 'flex', width: '100%', height: '100%', overflow: 'auto', background: 'rgb(40, 40, 40)' });
    this.#canvas = document.createElement('canvas');
    // Automatic margins centre a small desktop and let a large one scroll from its corner.
    Object.assign(this.#canvas.style, { margin: 'auto', flex: 'none', outline: 'none', touchAction: 'none', userSelect: 'none', cursor: 'none' });
    this.#canvas.width = this.#canvas.height = 0;
    this.#canvas.tabIndex = -1;
    this.#screen.append(this.#canvas);
    target.append(this.#screen);
    this.#context = this.#canvas.getContext('2d', { alpha: false });
    this.#listen();

    this.#channel = typeof urlOrChannel === 'string' || urlOrChannel instanceof URL
      ? new WebSocket(urlOrChannel, options.wsProtocols ?? [])
      : urlOrChannel;
    this.#channel.binaryType = 'arraybuffer';
    this.#channel.onmessage = (e) => this.#receive(new Uint8Array(e.data));
    this.#channel.onclose = () => this.#end(false);
    this.#channel.onerror = () => { this.#clean = false; };
    compile().then((module) => this.#start(module)).catch((e) => this.#fail(e));
  }

  // ── Properties ──────────────────────────────────────────────────────────────

  get capabilities() { return { power: this.#power }; }
  get clippingViewport() { return this.#clipping; }

  get background() { return this.#screen.style.background; }
  set background(v) { this.#screen.style.background = v; }

  get clipViewport() { return this.#clip; }
  set clipViewport(v) { this.#clip = Boolean(v); this.#layout(); }

  get scaleViewport() { return this.#scale; }
  set scaleViewport(v) { this.#scale = Boolean(v); this.#layout(); }

  get resizeSession() { return this.#resizeSession; }
  set resizeSession(v) { this.#resizeSession = Boolean(v); if (v) this.#askSize(); }

  get qualityLevel() { return this.#quality; }
  set qualityLevel(v) { this.#quality = level(v, 'qualityLevel'); this.#configure(); }

  get compressionLevel() { return this.#compression; }
  set compressionLevel(v) { this.#compression = level(v, 'compressionLevel'); this.#configure(); }

  // ── Methods ─────────────────────────────────────────────────────────────────

  /** No security type that needs this is supported. */
  approveServer() {}
  blur() { this.#canvas.blur(); }
  focus(options) { this.#canvas.focus(options); }
  disconnect() { this.#end(true); }
  machineShutdown() { this.#call((e, h) => e.bv_power(h, SHUTDOWN)); }
  machineReboot() { this.#call((e, h) => e.bv_power(h, REBOOT)); }
  machineReset() { this.#call((e, h) => e.bv_power(h, RESET)); }

  clipboardPasteFrom(text) {
    if (this.viewOnly) return;
    this.#call((e, h) => this.#core.lend(utf8.encode(text), (p, n) => e.bv_clipboard(h, p, n)));
  }

  sendCredentials(credentials) {
    Object.assign(this.#credentials, credentials);
    this.#sendCredentials();
  }

  sendKey(keysym, code, down) {
    if (this.viewOnly) return;
    if (down === undefined) {
      this.sendKey(keysym, code, true);
      this.sendKey(keysym, code, false);
      return;
    }
    this.#call((e, h) => e.bv_key(h, keysym ?? 0, SCAN[code] ?? 0, down ? 1 : 0));
  }

  sendCtrlAltDel() {
    const keys = [[0xffe3, 'ControlLeft'], [0xffe9, 'AltLeft'], [0xffff, 'Delete']];
    for (const [sym, code] of keys) this.sendKey(sym, code, true);
    for (const [sym, code] of keys.reverse()) this.sendKey(sym, code, false);
  }

  getImageData() {
    this.#paint();
    return this.#context.getImageData(0, 0, this.#canvas.width, this.#canvas.height);
  }

  toBlob(callback, type, quality) {
    this.#paint();
    this.#canvas.toBlob(callback, type, quality);
  }

  toDataURL(type, quality) {
    this.#paint();
    return this.#canvas.toDataURL(type, quality);
  }

  // ── Connection ──────────────────────────────────────────────────────────────

  #tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { detail })); }

  #start(module) {
    if (this.#over) return;
    const core = new Core(module);
    core.h = core.e.bv_new(...this.#settings());
    this.#core = core;
    if (this.#credentials.password !== undefined) this.#sendCredentials();
    if (RFB.jpegWorker && typeof Worker === 'function') {
      this.#helpers = new Helpers(module, (m) => this.#answer(m));
      core.e.bv_outside(core.h, 1);
    }
    const early = this.#early;
    this.#early = null;
    for (const data of early) this.#receive(data);
  }

  #settings() {
    return [this.#options.shared === false ? 0 : 1, 7, this.#quality, this.#compression, 1, 1];
  }

  #configure() { this.#call((e, h) => e.bv_configure(h, ...this.#settings())); }

  #sendCredentials() {
    const { username = '', password = '' } = this.#credentials;
    this.#call((e, h) => this.#core.lend(utf8.encode(username), (u, un) =>
      this.#core.lend(utf8.encode(password), (p, pn) => e.bv_credentials(h, u, un, p, pn))));
  }

  /** Runs something in the core and sends what it has to say. */
  #call(f) {
    if (!this.#core || this.#over) return undefined;
    try {
      const r = f(this.#core.e, this.#core.h);
      this.#flush();
      return r;
    } catch (e) {
      this.#fail(e);
      return undefined;
    }
  }

  #flush() {
    const { e, h, small } = this.#core;
    for (;;) {
      const n = e.bv_take_out(h, small, 4096);
      if (n === 0) return;
      const state = this.#channel.readyState;
      if (state === 1 || state === 'open') this.#channel.send(this.#core.bytes(small, n).slice());
    }
  }

  #receive(data) {
    if (this.#over) return;
    if (!this.#core) {
      this.#early?.push(data);
      return;
    }
    this.#queue.push(data);
    this.#work();
  }

  /** Feeds the queue until the core must wait for a picture. */
  #work() {
    try {
      while (this.#queue.length && !this.#over && !this.#core.e.bv_blocked(this.#core.h)) this.#feed(this.#queue.shift());
    } catch (e) {
      this.#fail(e);
    }
  }

  #feed(data) {
    let ready = this.#core.feed(data);
    for (;;) {
      if (this.#helpers) ready = this.#share(ready);
      this.#flush();
      this.#events(ready);
      // While pictures are missing, the size that a waiting event announces is not used yet.
      if (this.#over || !this.#core.fit()) return;
      this.#image = null;
      this.#canvas.width = this.#core.width;
      this.#canvas.height = this.#core.height;
      this.#layout();
      ready = this.#core.feed(new Uint8Array(0));
    }
  }

  #events(ready) {
    for (; ready > 0 && !this.#over; ready--) this.#handle(this.#core.event());
  }

  /** Gives new pictures to the helpers, or has them decoded here if they are few. */
  #share(ready) {
    const core = this.#core;
    for (;;) {
      const list = core.pictures();
      if (list.length === 0) return ready;
      let bytes = 0, size = 0;
      for (let i = 0; i < list.length; i += 4) {
        bytes += list[i + 1];
        size += list[i + 2] * list[i + 3] * 4;
      }
      if (this.#owed === 0 && size < ALONE) {
        ready = core.e.bv_pictures_keep(core.h, core.fb, core.fbSize);
        if (!core.e.bv_blocked(core.h)) return ready;
        ready = core.feed(new Uint8Array(0));
        continue;
      }
      this.#owed += size;
      this.#helpers.give(list, core.files(bytes));
      return ready;
    }
  }

  /** Pixels from a helper. */
  #answer({ list, good, pixels }) {
    if (this.#over) return;
    try {
      const core = this.#core;
      const all = core.hold(pixels);
      let ready = 0, at = 0;
      for (let i = 0; i < list.length; i += 4) {
        const size = list[i + 2] * list[i + 3] * 4;
        ready = core.e.bv_picture_put(core.h, list[i], all + at, good[i / 4] ? size : 0, core.fb, core.fbSize);
        at += size;
      }
      this.#owed -= at;
      this.#events(ready);
      if (this.#over) return;
      if (core.e.bv_blocked(core.h)) this.#feed(new Uint8Array(0));
      this.#work();
    } catch (e) {
      this.#fail(e);
    }
  }

  #handle(event) {
    const { a, b, c, d, data } = event;
    switch (event.kind) {
      case EVENT.connected:
        this.#ready = true;
        this.#tell('connect', {});
        this.#tell('desktopname', { name: text8.decode(data) });
        break;
      case EVENT.frame:
        // Several updates within one refresh of the screen are painted once.
        if (!this.#paintId) this.#paintId = requestAnimationFrame(() => { this.#paintId = 0; this.#paint(); });
        break;
      case EVENT.bell:
        this.#paint();
        this.#tell('bell', {});
        break;
      case EVENT.clipboard: this.#tell('clipboard', { text: text8.decode(data) }); break;
      case EVENT.cursor: this.#cursor(a, b, c, d, data); break;
      case EVENT.name: this.#tell('desktopname', { name: text8.decode(data) }); break;
      case EVENT.credentials: this.#tell('credentialsrequired', { types: a & 1 ? ['username', 'password'] : ['password'] }); break;
      case EVENT.refused:
        this.#tell('securityfailure', data.length ? { status: a, reason: text8.decode(data) } : { status: a });
        this.#end(false);
        break;
      case EVENT.failed: this.#fail(new Error(text8.decode(data))); break;
      case EVENT.abilities: {
        const can = this.#core.e.bv_abilities(this.#core.h);
        const power = (can & POWER) !== 0;
        if (power !== this.#power) {
          this.#power = power;
          this.#tell('capabilities', { capabilities: this.capabilities });
        }
        if (can & RESIZE && this.#resizeSession) this.#askSize();
        break;
      }
    }
  }

  #fail(error) {
    if (this.#over) return;
    console.error('RFB:', error);
    this.#end(false);
  }

  #end(asked) {
    if (this.#over) return;
    if (asked) this.#releaseAll();
    this.#over = true;
    const clean = asked && this.#clean;
    this.#channel.onmessage = this.#channel.onclose = this.#channel.onerror = null;
    try { this.#channel.close(); } catch { /* it was never open */ }
    cancelAnimationFrame(this.#paintId);
    clearTimeout(this.#moveTimer);
    clearTimeout(this.#resizeTimer);
    clearTimeout(this.#gesture?.timer);
    this.#observer.disconnect();
    this.#screen.remove();
    this.#helpers?.stop();
    this.#queue = [];
    // The instance and its memory go with the last reference.
    this.#core = null;
    this.#image = null;
    // After the constructor's caller could add listeners, and never inside another event.
    queueMicrotask(() => this.#tell('disconnect', { clean }));
  }

  // ── Screen ──────────────────────────────────────────────────────────────────

  #paint() {
    const core = this.#core;
    if (!core?.fb) return;
    // The view dies when the core's memory grows.
    if (this.#image?.data.buffer !== core.e.memory.buffer) {
      const pixels = new Uint8ClampedArray(core.e.memory.buffer, core.fb, core.fbSize);
      this.#image = new ImageData(pixels, core.width, core.height);
    }
    const n = core.e.bv_take_damage(core.h, core.small, 129 * 4);
    const r = core.words(core.small, n * 4);
    for (let i = 0; i < n * 4; i += 4) this.#context.putImageData(this.#image, 0, 0, r[i], r[i + 1], r[i + 2], r[i + 3]);
  }

  #cursor(w, h, x, y, data) {
    if (w === 0 || h === 0 || data.length < w * h * 4) {
      this.#canvas.style.cursor = 'none';
      return;
    }
    const c = document.createElement('canvas');
    c.width = w;
    c.height = h;
    c.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(data.buffer, 0, w * h * 4), w, h), 0, 0);
    this.#canvas.style.cursor = `url(${c.toDataURL()}) ${x} ${y}, default`;
  }

  #layout() {
    const { width, height, style } = this.#canvas;
    const w = this.#screen.clientWidth, h = this.#screen.clientHeight;
    this.#screen.style.overflow = this.#scale || this.#clip ? 'hidden' : 'auto';
    const k = this.#scale && width && height ? Math.min(w / width, h / height) : 1;
    style.width = `${width * k}px`;
    style.height = `${height * k}px`;
    const clipping = this.#clip && !this.#scale && (width > w || height > h);
    if (clipping !== this.#clipping) {
      this.#clipping = clipping;
      this.#tell('clippingviewport', clipping);
    }
  }

  #askSize() {
    clearTimeout(this.#resizeTimer);
    this.#resizeTimer = setTimeout(() => {
      if (!this.#ready || this.viewOnly) return;
      const w = Math.min(this.#screen.offsetWidth, 65535), h = Math.min(this.#screen.offsetHeight, 65535);
      if (w && h && (w !== this.#canvas.width || h !== this.#canvas.height)) this.#call((e, s) => e.bv_resize(s, w, h));
    }, 200);
  }

  // ── Input ───────────────────────────────────────────────────────────────────

  #listen() {
    const on = (type, f, options) => this.#canvas.addEventListener(type, f, options);
    on('keydown', (e) => this.#keyDown(e));
    on('keyup', (e) => this.#keyUp(e));
    on('blur', () => this.#releaseAll());
    on('contextmenu', (e) => e.preventDefault());
    // Buttons 4 and 5 would leave the page.
    on('mousedown', (e) => e.preventDefault());
    on('mouseup', (e) => e.preventDefault());
    on('pointerdown', (e) => this.#pointerDown(e));
    on('pointermove', (e) => this.#pointerMove(e));
    on('pointerup', (e) => this.#pointerUp(e));
    on('pointercancel', (e) => this.#pointerUp(e));
    on('wheel', (e) => this.#wheelTurn(e), { passive: false });
    this.#observer = new ResizeObserver(() => {
      this.#layout();
      if (this.#resizeSession) this.#askSize();
    });
    this.#observer.observe(this.#screen);
  }

  #keysym(e) {
    const { key, location } = e;
    if (location === 3 && PAD[key] !== undefined) return PAD[key];
    const named = KEYS[key];
    if (named !== undefined) return Array.isArray(named) ? named[location === 2 ? 1 : 0] : named;
    // One character, which may be two UTF-16 units. Dead and composing keys have names and are skipped.
    const c = key.codePointAt(0);
    return String.fromCodePoint(c).length === key.length ? this.#core.e.bv_keysym(c) : 0;
  }

  #keyDown(e) {
    if (!this.#core || this.viewOnly) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.isComposing) return;
    const id = e.code || e.key;
    // Windows sends a left Control of its own with AltGr.
    if (e.key === 'AltGraph' && this.#held.has('ControlLeft')) this.#release('ControlLeft');
    const sym = this.#held.get(id) ?? this.#keysym(e);
    if (!sym && !SCAN[e.code]) return;
    this.#held.set(id, sym);
    this.sendKey(sym, e.code, true);
    // macOS never reports the release of a key pressed with Command, nor that of Caps Lock.
    if (MAC && ((e.metaKey && e.key !== 'Meta') || e.key === 'CapsLock')) this.#release(id);
  }

  #keyUp(e) {
    if (!this.#core) return;
    e.preventDefault();
    e.stopPropagation();
    this.#release(e.code || e.key);
  }

  #release(id) {
    const sym = this.#held.get(id);
    if (sym === undefined) return;
    this.#held.delete(id);
    this.sendKey(sym, id, false);
  }

  #releaseAll() { for (const id of [...this.#held.keys()]) this.#release(id); }

  #place(e) {
    const box = this.#canvas.getBoundingClientRect();
    const x = Math.floor((e.clientX - box.left) * this.#canvas.width / (box.width || 1));
    const y = Math.floor((e.clientY - box.top) * this.#canvas.height / (box.height || 1));
    this.#at = { x: Math.max(0, Math.min(x, this.#canvas.width - 1)), y: Math.max(0, Math.min(y, this.#canvas.height - 1)) };
  }

  #point(extra = 0) {
    clearTimeout(this.#moveTimer);
    this.#moveTimer = 0;
    if (this.viewOnly) return;
    this.#call((e, h) => e.bv_pointer(h, this.#at.x, this.#at.y, this.#buttons | extra));
  }

  /** Presses and releases buttons, as a turn of the wheel does. */
  #click(bit) {
    this.#point(bit);
    this.#point();
  }

  #pointerDown(e) {
    if (this.focusOnClick) this.focus({ preventScroll: true });
    this.#canvas.setPointerCapture(e.pointerId);
    if (this.dragViewport && this.#clipping) {
      this.#drag = { x: e.clientX, y: e.clientY };
      return;
    }
    if (e.pointerType === 'touch') {
      this.#touchDown(e);
      return;
    }
    this.#place(e);
    this.#buttons = buttonsOf(e.buttons);
    this.#point();
  }

  #pointerMove(e) {
    if (this.#drag) {
      this.#screen.scrollBy(this.#drag.x - e.clientX, this.#drag.y - e.clientY);
      this.#drag = { x: e.clientX, y: e.clientY };
      return;
    }
    if (e.pointerType === 'touch') {
      this.#touchMove(e);
      return;
    }
    this.#place(e);
    const buttons = buttonsOf(e.buttons);
    // A second button pressed or released arrives as a move.
    if (buttons !== this.#buttons) {
      this.#buttons = buttons;
      this.#point();
    } else {
      this.#moveTimer ||= setTimeout(() => this.#point(), MOVE_MS);
    }
  }

  #pointerUp(e) {
    if (this.#drag) {
      this.#drag = null;
      return;
    }
    if (e.pointerType === 'touch') {
      this.#touchUp(e);
      return;
    }
    this.#place(e);
    this.#buttons = buttonsOf(e.buttons);
    this.#point();
  }

  #wheelTurn(e) {
    e.preventDefault();
    this.#place(e);
    const unit = [1, 19, 400][e.deltaMode] ?? 1;
    this.#roll(e.deltaX * unit, e.deltaY * unit);
  }

  #roll(dx, dy) {
    for (const [axis, delta, less, more] of [['y', dy, 8, 16], ['x', dx, 32, 64]]) {
      this.#wheel[axis] += delta;
      while (Math.abs(this.#wheel[axis]) >= WHEEL_STEP) {
        const up = this.#wheel[axis] < 0;
        this.#wheel[axis] += up ? WHEEL_STEP : -WHEEL_STEP;
        this.#click(up ? less : more);
      }
    }
  }

  // One finger is the left button, held long it is the right one; two fingers tap for the right button and drag to scroll.
  #touchDown(e) {
    this.#touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (this.#touches.size === 1) {
      this.#place(e);
      const g = { kind: 'tap', x: e.clientX, y: e.clientY, timer: 0 };
      g.timer = setTimeout(() => {
        if (g.kind !== 'tap') return;
        g.kind = 'done';
        this.#click(4);
      }, LONG_PRESS_MS);
      this.#gesture = g;
    } else if (this.#touches.size === 2 && this.#gesture?.kind === 'tap') {
      clearTimeout(this.#gesture.timer);
      this.#gesture.kind = 'two';
    }
  }

  #touchMove(e) {
    const last = this.#touches.get(e.pointerId), g = this.#gesture;
    if (!last || !g) return;
    this.#touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (g.kind === 'tap' && Math.hypot(e.clientX - g.x, e.clientY - g.y) > 10) {
      clearTimeout(g.timer);
      g.kind = 'drag';
      this.#buttons = 1;
      this.#point();
    }
    if (g.kind === 'drag') {
      this.#place(e);
      this.#moveTimer ||= setTimeout(() => this.#point(), MOVE_MS);
    }
    if (g.kind === 'two' && Math.hypot(e.clientX - last.x, e.clientY - last.y) > 3) g.kind = 'scroll';
    if (g.kind === 'scroll') this.#roll((last.x - e.clientX) / 2, (last.y - e.clientY) / 2);
  }

  #touchUp(e) {
    if (!this.#touches.delete(e.pointerId)) return;
    const g = this.#gesture;
    if (!g) return;
    clearTimeout(g.timer);
    if (g.kind === 'tap') this.#click(1);
    if (g.kind === 'two') {
      g.kind = 'done';
      this.#click(4);
    }
    if (g.kind === 'drag') {
      this.#place(e);
      this.#buttons = 0;
      this.#point();
      g.kind = 'done';
    }
    if (this.#touches.size === 0) this.#gesture = null;
  }
}

function level(v, name) {
  if (!Number.isInteger(v) || v < 0 || v > 9) throw new RangeError(`${name} must be an integer from 0 to 9`);
  return v;
}

/** From the order of the DOM (left, right, middle, back, forward) to that of VNC. */
function buttonsOf(b) {
  return (b & 1) | (b & 4) >> 1 | (b & 2) << 1 | (b & 8) << 4 | (b & 16) << 4;
}
