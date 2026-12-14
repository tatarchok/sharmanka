const { Worker } = require('node:worker_threads');
const path = require('node:path');
let worker;
let config;
let serial = 0;
const pending = new Map();

function fail(error) {
  for (const task of pending.values()) task.reject(error);
  pending.clear();
}

function call(method, args = [], onProgress) {
  if (!worker) return Promise.reject(new Error('Ядро не запущено'));
  return new Promise((resolve, reject) => {
    const id = ++serial;
    pending.set(id, { resolve, reject, onProgress });
    try { worker.postMessage({ id, method, args }); }
    catch (e) { pending.delete(id); reject(e); }
  });
}

async function open(profile, legacy) {
  // Worker scripts need a real filesystem path outside the asar archive.
  const real = file => file.replace(/app\.asar([\\/])/, 'app.asar.unpacked$1');
  const addon = real(path.join(__dirname, '../../native/sharmanka.node'));
  worker = new Worker(real(path.join(__dirname, 'native-worker.js')), { workerData: { profile, legacy, addon } });
  worker.on('message', ({id, result, error, progress, library}) => {
    const task = pending.get(id);
    if (!task) return;
    if (progress) { task.onProgress?.(progress); return; }
    pending.delete(id);
    if (library) config.library = library;
    if (error) task.reject(new Error(error));
    else task.resolve(result);
  });
  worker.on('error', fail);
  worker.on('exit', () => {
    worker = null;
    fail(new Error('Ядро завершило работу'));
  });
  config = await call('open');
  return {
    get: key => key ? config[key] : config,
    save: async patch => { config = await call('save', [patch]); },
    set: async (key, value) => { config = await call('set', [key, value]); }
  };
}

async function close() {
  if (!worker) return;
  await call('stopProxies');
  await worker?.terminate();
}

module.exports = { open, call, close };