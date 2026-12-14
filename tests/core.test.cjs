const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const crypto = require('node:crypto');
const { Core, saveDownload, selectStream, pickAccent } = require('../native/sharmanka.node');

function sandbox(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sharmanka-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}
function wave() {
  const wav = Buffer.alloc(16044);
  wav.write('RIFF'); wav.writeUInt32LE(16036, 4); wav.write('WAVEfmt ', 8);
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(16000, 28);
  wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34);
  wav.write('data', 36); wav.writeUInt32LE(16000, 40);
  return wav;
}

test('library, rescan, playlist edits and likes survive a stale settings save and restart', async t => {
  const root = sandbox(t);
  const album = path.join(root, 'Альбом 1');
  fs.mkdirSync(album);
  const file = path.join(album, 'Test.wav');
  fs.writeFileSync(file, wave());
  const sentinel = path.join(album, 'readme.txt');
  fs.writeFileSync(sentinel, 'keep');
  let core = new Core(root, []);
  const run = async (name, ...args) => JSON.parse(await core.run(name, args, {}));
  core.save({ library: { musicFolder: root, folders: [root] } });
  const old = core.get();
  const [track] = await run('scan-folders');
  assert.equal(track.duration, 1);
  assert.equal(track.id, crypto.createHash('md5').update(file.toLowerCase()).digest('hex'));
  assert.equal(core.progress('scan').processed, 1);
  assert.equal(await run('toggle-like', track.id), true);
  const [playlist] = await run('create-playlist', 'Mix', [track.id, track.id]);
  assert.equal(playlist.tracksCount, 1);
  await run('rename-playlist', playlist.id, 'New');
  await run('update-track', { id: track.id, artist: 'Музыкант' });
  core.save({ ...old, volume: 0.4 });
  core = new Core(root, []);
  assert.equal(core.get().volume, 0.4);
  const [again] = await run('scan-folders');
  assert.equal(again.artist, 'Музыкант');
  assert.equal(again.isLiked, true);
  assert.equal((await run('get-playlists'))[0].name, 'New');
  const [item] = await run('get-albums');
  assert.equal(item.tracksCount, 1);
  await run('update-album', { id: item.id, title: 'Title' });
  assert.equal((await run('get-albums'))[0].title, 'Title');
  await run('delete-album', item.id, true);
  assert.equal(fs.existsSync(file), false);
  assert.equal(fs.readFileSync(sentinel, 'utf8'), 'keep');
  assert.equal((await run('get-playlists'))[0].tracksCount, 0);
});

test('WebDAV lists, streams tag headers, preserves URL encoding and rejects other hosts', async t => {
  const dir = sandbox(t);
  let fetched = 0;
  const server = http.createServer((req, res) => {
    if (req.headers.authorization !== 'Basic dTpw') return res.writeHead(401).end();
    if (req.method === 'PROPFIND') {
      res.writeHead(207, {'Content-Type':'application/xml'});
      res.end('<d:multistatus xmlns:d="DAV:"><d:response><d:href>/music/</d:href><d:collection/></d:response>' +
        '<d:response><d:href>/music/one%20song.wav</d:href><d:getcontentlength>16044</d:getcontentlength></d:response>' +
        '<d:response><d:href>https://invalid.example/f.wav</d:href></d:response></d:multistatus>');
    } else {
      if (req.url === '/music/one%20song.wav' && req.headers.range) fetched++;
      res.writeHead(206).end(wave());
    }
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => server.close());
  const auth = {url: 'http://127.0.0.1:' + server.address().port + '/music', username:'u', password:'p'};
  const core = new Core(dir, []);
  core.save({library:{musicFolder:auth.url}});
  const run = async (cmd,...args) => JSON.parse(await core.run(cmd,args,auth));
  assert.equal((await run('remote:test',auth)).files,1);
  const tracks = await run('scan-folders');
  assert.equal(tracks.length,1);
  assert.equal(tracks[0].filename,'one song.wav');
  assert.equal(tracks[0].duration,1);
  await run('scan-folders');
  assert.equal(fetched,1);
});

test('artwork, tags and WebAssembly player', async t => {
  assert.match(pickAccent(Buffer.from([0,0,255,255])),/^#/);
  const dir=sandbox(t);
  const bytes=Buffer.alloc(10);
  const metadata={title:'Test/Track',artist:'Song'};
  const a=await saveDownload(dir,bytes,metadata,null);
  const b=await saveDownload(dir,bytes,metadata,null);
  assert.notEqual(a.filePath,b.filePath);
  assert.equal(fs.readFileSync(a.filePath).subarray(0,3).toString(),'ID3');
  assert.equal(selectStream([{url:'first'},{url:'second',format:{protocol:'progressive',mime_type:'audio/mpeg'}}]).url,'second');
  const p = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('target/player.wasm'))).exports;
  assert.equal(p.advance(5,4,0,1,100),0);
  assert.equal(p.advance(5,4,0,2,100),-2);
  assert.equal(p.advance(5,4,0,0,100),-1);
  assert.equal(p.advance(5,2,-1,0,4),-2);
  assert.equal(p.after_move(3,2,4),2);
  assert.equal(p.after_remove(5,4,4,0),3);
  const ptr=p.shuffle(20000,42);
  assert.equal(new Set(new Uint32Array(p.memory.buffer,ptr,20000)).size,20000);
  new Uint8Array(p.memory.buffer,p.spectrum_input(),512).fill(255);
  assert.equal(p.analyze(48000,1,500),1);
  assert.ok(new Float32Array(p.memory.buffer,p.spectrum_output(),21)[19] > 0.5);
});
test('legacy profile and newly added album folder persist after switching tabs', async t => {
  const dir = sandbox(t);
  const old = path.join(dir,'old');
  const album = path.join(dir,'Альбом');
  const dest = path.join(dir,'new');
  fs.mkdirSync(old);
  fs.mkdirSync(album);
  fs.writeFileSync(path.join(album,'first.wav'),wave());
  fs.writeFileSync(path.join(old,'config.json'),JSON.stringify({
    settings: {appearance:{bgDim:22}}, library:{likedTrackIds:['sample']}
  }));
  let core = new Core(dest,[old]);
  const stale = core.get();
  const result = JSON.parse(await core.run('add-album-folder',[album],{}));
  assert.equal(result.album.tracksCount,1);
  stale.settings.activeTab='spotify';
  core.save(stale);
  core = new Core(dest,[]);
  assert.equal(core.get('settings').appearance.bgDim,22);
  assert.equal(core.get('settings').activeTab,'spotify');
  assert.deepEqual(core.get('library').likedTrackIds,['sample']);
  assert.equal(JSON.parse(await core.run('get-tracks',[],{})).length,1);
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(old,'config.json'))).settings,{appearance:{bgDim:22}});
});

test('direct, HTTP and SOCKS session rules remain independent', async () => {
  const { proxyRules, stopProxies } = require('../native/sharmanka.node');
  assert.equal(await proxyRules('soundcloud',{enabled:false}), null);
  const cfg = {enabled:true,host:'localhost',port:'1080',type:'socks5'};
  assert.equal(await proxyRules('soundcloud',cfg),'socks5://localhost:1080');
  assert.equal(await proxyRules('yandex',{...cfg,type:'http'}),'http://localhost:1080');
  try {
    assert.match(await proxyRules('soundcloud',{...cfg,username:'demo',password:'demo'}),/^http:\/\/127\.0\.0\.1:\d+$/);
    await assert.rejects(proxyRules('yandex',{...cfg,port:'70000'}));
  } finally { stopProxies(); }
});

test('worker serializes data, propagates changes and exits cleanly', async t => {
  const folder = sandbox(t);
  const worker = require('../src/main/native');
  const config = await worker.open(folder, []);
  try {
    await config.save({ volume:0.23 });
    assert.equal(config.get().volume,0.23);
    const files = await worker.call('run',['get-tracks',[],{},'']);
    assert.deepEqual(files,[]);
    const rows = await worker.call('run',['create-playlist',['Рабочий список',[]],{},'']);
    assert.equal(config.get('library').playlists[0].id,rows[0].id);
    const saved=await worker.call('saveDownload',[folder,Buffer.alloc(100),{title:'One',artist:'Two'},null]);
    assert.ok(fs.existsSync(saved.filePath));
    const accent=await worker.call('pickAccent',[Buffer.from([0,0,255,255])]);
    assert.match(accent,/^#[a-f0-9]{6}$/);
  } finally { await worker.close(); }
});

test('Spotify sidebar ad breaks mute the captured audio, retain the song and restore volume', () => {
  const vm = require('node:vm');
  const source = fs.readFileSync('src/injected/spotify/preload.js','utf8');
  const playerSource = fs.readFileSync('src/renderer/js/local-player.js','utf8');
  let hidden = false, gain, tick, observe, release;
  let marker = false, skipped = 0;
  const panel = {
    textContent: '',
    toggleAttribute: (_, enabled) => { hidden = enabled; },
    removeAttribute: () => { hidden = false; },
    querySelector: () => null
  };
  const controls = {
    matches: () => false,
    querySelector: selector => selector.includes('ad-controls') && marker ? {} : null,
    querySelectorAll: () => []
  };
  const document = {
    addEventListener() {},
    querySelectorAll: () => [],
    querySelector(selector) {
      if (selector.includes('Desktop_PanelContainer_Id')) return panel;
      if (selector.includes('now-playing-bar')) return controls;
      if (selector.includes('skip-forward')) return {click:()=>skipped++};
      return null;
    }
  };
  const Player = vm.runInNewContext(playerSource.slice(0,playerSource.indexOf('window.localPlayer = new UniversalPlayerManager()')) +
    '\nUniversalPlayerManager', {document});
  const player = Object.assign(Object.create(Player.prototype), {
    serviceMetadata:{spotify:{isPlaying:false}}, audio:{volume:0.31}, eqAudioCtx:{currentTime:0}
  });
  const events=[];
  const ctx = {
    document, navigator:{mediaSession:{metadata:{title:'Track'}}},
    window:{ dispatchEvent({detail}) {
      events.push(detail);
      if (detail.event==='ad') player.setSpotifyAdPlaying(detail.data.isAd);
    } },
    HTMLMediaElement:class {play(){}},
    MutationObserver:class {constructor(cb){observe=cb} observe(){} disconnect(){}},
    CustomEvent:class {constructor(_,data){this.detail=data.detail}},
    setInterval: cb => {tick=cb},
    setTimeout: cb => {release=cb;return 1},
    clearTimeout: () => {release=null}
  };
  vm.runInNewContext(source.slice(source.indexOf('function installPlaybackBridge(')) +
    "\ninstallPlaybackBridge('test')",ctx);
  tick();
  panel.textContent = 'Скачай Spotify для Windows Скачай бесплатное приложение';
  observe();
  assert.ok(hidden && !player.spotifyAdPlaying);
  panel.textContent = 'Воспроизведение продолжитсяCar lingsОбъявление • 1 из 3До окончания перерыва: 1 мин. 7 сек.';
  observe();
  assert.ok(hidden && player.spotifyAdPlaying);
  ctx.navigator.mediaSession.metadata.title='Advertiser';
  tick();
  ctx.window.musicHubBridge.next();
  assert.equal(skipped,0);
  assert.equal(events.filter(x=>x.event==='track').length,1);
  panel.textContent = '';
  observe();
  assert.ok(release && player.spotifyAdPlaying);
  panel.textContent = 'Music will resume Ad • 2 of 3';
  observe();
  assert.ok(!release && hidden && player.spotifyAdPlaying);
  player.spotifyAudio={connected:true,gain:{gain:{setTargetAtTime:value=>{gain=value}}}};
  player.syncSpotifyAudio();
  assert.equal(gain,0);
  panel.textContent = 'Track';
  observe(); release();
  assert.equal(gain,0.31);
  assert.ok(!hidden && !player.spotifyAdPlaying);
  marker=true;observe();assert.equal(gain,0);
  marker=false;observe();release();assert.equal(gain,0.31);
  ctx.window.musicHubBridge.next();assert.equal(skipped,1);
});
