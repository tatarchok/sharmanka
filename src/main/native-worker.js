// The addon and its completion queue live entirely on this worker's Node loop.
const { parentPort, workerData } = require('node:worker_threads');
const addon = require(workerData.addon);
const core = new addon.Core(workerData.profile, workerData.legacy);

const actions = {
  open: () => core.get(),
  save: patch => { core.save(patch); return core.get(); },
  set: (field, value) => { core.set(field, value); return core.get(); },
  async run(id, command, args, auth, channel) {
    const report = () => {
      const progress = core.progress(channel);
      if (progress) parentPort.postMessage({id, progress});
    };
    const timer = channel && setInterval(report, 125);
    try {
      return JSON.parse(await core.run(command, args, auth));
    } finally {
      if (timer) { clearInterval(timer); report(); }
    }
  },
  pickAccent: bitmap => addon.pickAccent(Buffer.from(bitmap.buffer, bitmap.byteOffset, bitmap.byteLength)),
  selectStream: addon.selectStream,
  proxyRules: addon.proxyRules,
  testProxy: addon.testProxy,
  stopProxies: addon.stopProxies,
  demuxTs: input => addon.demuxTs(Buffer.from(input.buffer, input.byteOffset, input.byteLength)),
  saveDownload: (folder, input, meta, art) => addon.saveDownload(folder,
    Buffer.from(input.buffer, input.byteOffset, input.byteLength), meta,
    art && Buffer.from(art.buffer, art.byteOffset, art.byteLength))
};
const changesLibrary = new Set(['add-album-folder', 'update-album', 'delete-album', 'toggle-like',
  'delete-track', 'create-playlist', 'rename-playlist', 'set-playlist-tracks', 'remove-from-playlist',
  'add-to-playlist', 'delete-playlist']);
parentPort.on('message', async ({id, method, args}) => {
  try {
    const result = method === 'run' ? await actions.run(id, ...args) : await actions[method](...args);
    const library = method === 'run' && changesLibrary.has(args[0]) ? core.get('library') : undefined;
    parentPort.postMessage({ id, result, library });
  } catch (err) {
    parentPort.postMessage({ id, error: err.message });
  }
});