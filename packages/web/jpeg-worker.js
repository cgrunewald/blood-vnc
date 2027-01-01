// Decodes JPEG pictures for rfb.js, in a core of its own.
let e, decoder, file = 0, fileSize = 0, px = 0, pxSize = 0;

function room(p, size, want) {
  if (want <= size) return [p, size];
  if (p) e.blood_free(p, size);
  const q = e.blood_alloc(want, 16) >>> 0;
  if (q === 0) throw new Error('out of memory');
  return [q, want];
}

// First the compiled module; then { list: [id, bytes, width, height, ...], files }. The answer has the pixels of all,
// one after another, and which were good.
onmessage = ({ data }) => {
  if (data instanceof WebAssembly.Module) {
    e = new WebAssembly.Instance(data, {}).exports;
    e.__wasm_call_ctors?.();
    decoder = e.bv_jpeg_new();
    return;
  }
  const { list, files } = data;
  let total = 0;
  for (let i = 0; i < list.length; i += 4) total += list[i + 2] * list[i + 3] * 4;
  [file, fileSize] = room(file, fileSize, files.length);
  [px, pxSize] = room(px, pxSize, total);
  new Uint8Array(e.memory.buffer, file, files.length).set(files);
  const good = [];
  let from = file, to = px;
  for (let i = 0; i < list.length; i += 4) {
    const size = list[i + 2] * list[i + 3] * 4;
    good.push(e.bv_jpeg_decode(decoder, from, list[i + 1], list[i + 2], list[i + 3], to, size) === 1);
    from += list[i + 1];
    to += size;
  }
  const pixels = new Uint8Array(e.memory.buffer, px, total).slice();
  postMessage({ list, good, pixels }, [pixels.buffer]);
};
