// Accent color from album artwork ("цвет интерфейса из обложки").
// Runs in the main process: artwork comes from atom://, data:, file:// and remote CDNs, which
// would taint a canvas in the renderer. The image is decoded with nativeImage, downscaled,
// and the most vivid well-represented hue is picked, then tuned to read well on a dark UI.
const fs = require('fs');
const path = require('path');
const { nativeImage, net } = require('electron');

const cache = new Map();

async function loadImageBuffer(src, artCacheDir) {
  if (!src || typeof src !== 'string') return null;
  if (src.startsWith('data:')) {
    const m = src.match(/^data:[^;,]*(;base64)?,(.*)$/);
    if (!m) return null;
    return m[1] ? Buffer.from(m[2], 'base64') : Buffer.from(decodeURIComponent(m[2]));
  }
  if (src.startsWith('atom://art/')) {
    const file = decodeURI(src.replace(/^atom:\/\/art\//, '').split('?')[0]);
    const full = path.join(artCacheDir, file);
    return fs.existsSync(full) ? fs.readFileSync(full) : null;
  }
  if (src.startsWith('file://')) {
    const p = decodeURIComponent(new URL(src).pathname).replace(/^\/([a-zA-Z]:)/, '$1');
    return fs.existsSync(p) ? fs.readFileSync(p) : null;
  }
  if (/^https?:\/\//i.test(src)) {
    const res = await net.fetch(src, { signal: AbortSignal.timeout(8000) });
    if (!res.ok) return null;
    return Buffer.from(await res.arrayBuffer());
  }
  return null;
}

const native = require('./native');

async function accentFromCover(src, artCacheDir) {
  if (!src) return null;
  if (cache.has(src)) return cache.get(src);
  let color = null;
  try {
    const buffer = await loadImageBuffer(src, artCacheDir);
    if (buffer && buffer.length) {
      const img = nativeImage.createFromBuffer(buffer);
      if (!img.isEmpty()) {
        const small = img.resize({ width: 48, height: 48, quality: 'good' });
        color = await native.call('pickAccent', [small.toBitmap()]);
      }
    }
  } catch (e) {
    color = null;
  }
  cache.set(src, color);
  if (cache.size > 300) cache.delete(cache.keys().next().value);
  return color;
}

module.exports = { accentFromCover };
