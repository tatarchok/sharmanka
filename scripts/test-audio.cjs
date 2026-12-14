// Exercise real Chromium preloads, Web Audio and tab capture without logging
// in or streaming music. HTTPS is intercepted only in disposable test sessions.
const { session } = require('electron');

function install(win, wav) {
  win.webContents.on('did-attach-webview', (_, guest) => {
    guest.on('preload-error', (_, file, error) => console.error(file, error));
    guest.on('console-message', ({ level, message }) => {
      if (level === 'error') console.error(message);
    });
  });
  const tone = Buffer.from(wav);
  for (let i=0; i<8000; i++) tone.writeInt16LE(Math.round(1024*Math.sin(i*Math.PI/4)),44+2*i);
  const html = `<!DOCTYPE html><script>
    window.early = !!window.musicHubBridge;
    window.firstVolume = window._currentVolume;
    window.filters = [];
    const create = AudioContext.prototype.createBiquadFilter;
    AudioContext.prototype.createBiquadFilter = function() {
      const node = create.call(this);
      filters.push(node);
      return node;
    };
    window.song = new Audio('data:audio/wav;base64,${wav.toString('base64')}');
    if (location.hostname !== 'open.spotify.com') {
      window.silent = song.src;
      song.src = 'data:audio/wav;base64,${tone.toString('base64')}';
      const ctx = new AudioContext();
      window.meter = ctx.createAnalyser();
      const quiet = ctx.createGain();
      quiet.gain.value = 0;
      ctx.createMediaElementSource(song).connect(meter).connect(quiet).connect(ctx.destination);
      song.loop = true;
      song.volume = 1;
      window.firstSample = [song.volume, filters[0]?.gain.value];
      song.play();
      song.volume = 1;
    }
  </script>`;
  for (const partition of ['soundcloud', 'yandexmusic', 'spotify']) {
    session.fromPartition('persist:' + partition).protocol.handle('https',
      () => new Response(html, { headers: { 'Content-Type': 'text/html' } }));
  }
}

async function check() {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const results = {};
  const player = window.localPlayer;
  for (const service of ['soundcloud', 'yandex', 'spotify']) {
    const view = document.getElementById('wv-' + service);
    const ready = new Promise(resolve => view.addEventListener('dom-ready', resolve, { once: true }));
    window.appController.switchTab(service);
    await ready;
    const run = fn => view.executeJavaScript('(' + fn.toString() + ')()');
    if (!await run(() => window.early)) throw Error(service + ': bridge missing before first script');
    if (service !== 'spotify') {
      const start = await run(() => [firstVolume, ...firstSample, song.volume]);
      if (view.isAudioMuted() || String(start) !== '0.125,0.125,-6,0.125') {
        throw Error(service + ': initial volume/EQ ' + start + ' muted=' + view.isAudioMuted());
      }
      const peak = await run(async () => {
        const samples = new Float32Array(meter.fftSize);
        for (let i=0; i<40; i++) {
          await new Promise(resolve => setTimeout(resolve, 25));
          meter.getFloatTimeDomainData(samples);
          const peak = Math.max(...samples);
          if (peak > 0) return peak;
        }
        return 0;
      });
      // The WAV has a peak of 1/32. The site tries to set volume to 100%.
      if (peak < 0.003 || peak > 0.005) throw Error(service + ': measured peak ' + peak);
      player.setVolume(0);
      if (await run(() => { song.volume = 1; return song.volume; }) !== 0) throw Error(service + ': mute');
      player.setVolume(0.125);
      const volume = await run(async () => {
        song.pause();
        const plain = new Audio(window.silent);
        plain.volume = 1;
        const before = plain.volume;
        await plain.play();
        plain.volume = 1;
        plain.pause();
        return [before, plain.volume, filters[10]?.gain.value];
      });
      if (String(volume) !== '0,0.125,-6') throw Error(service + ': plain media ' + volume);
      player.setVolume(0);
      player.setEqualizer({ enabled: false });
      const reloaded = new Promise(resolve => view.addEventListener('dom-ready', resolve, { once: true }));
      view.reload();
      await reloaded;
      const restart = await run(() => [firstVolume, ...firstSample, song.volume]);
      if (view.isAudioMuted() || String(restart) !== '0,0,0,0') throw Error(service + ': reload ' + restart);
      player.setEqualizer({ enabled: true });
      player.setVolume(0.125);
      const restored = await run(() => [song.volume, filters[0]?.gain.value]);
      if (String(restored) !== '0.125,-6') throw Error(service + ': live settings ' + restored);
      results[service] = { start, peak, fallback: volume, restart };
    } else {
      if (!view.isAudioMuted()) throw Error('Spotify direct output is unmuted');
      await run(async () => {
        const ctx = new AudioContext();
        const tone = ctx.createOscillator();
        const low = ctx.createGain();
        low.gain.value = 0.01;
        tone.connect(low).connect(ctx.destination);
        tone.start();
        song.loop = true;
        await song.play();
      });
      if (!player.spotifyAudio?.connected) throw Error('Spotify started before audio was ready');
      const output = player.spotifyAudio;
      if (!output?.connected || !view.isAudioMuted()) throw Error('Spotify capture failed');
      const analyser = player.eqAudioCtx.createAnalyser();
      output.source.connect(analyser);
      const buffer = new Float32Array(analyser.fftSize);
      for (let i=0; i<60; i++) {
        await wait(50);
        analyser.getFloatTimeDomainData(buffer);
        if (buffer.some(x => Math.abs(x) > 0.0001)) break;
      }
      if (!buffer.some(x => Math.abs(x) > 0.0001)) throw Error('Silent Spotify capture');
      if (output.gain.gain.value !== 0.125 || player.eqFilters[0].gain.value !== -6) throw Error('Spotify gain/EQ');
      results.spotify = { captured: true, gain: output.gain.gain.value };
      player.stopSpotifyAudio();
      if (!view.isAudioMuted()) throw Error('Spotify unmuted after disconnect');
    }
  }
  return results;
}

module.exports = { install, run: win => win.webContents.executeJavaScript('(' + check.toString() + ')()') };
