// Separate, disposable Chromium and library profile. Run with npm run smoke.
const { app } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const dir = process.env.SHARMANKA_TEST_PROFILE;
if (!dir || fs.readdirSync(dir).length) throw Error('Run npm run smoke with a new test profile');
app.setPath('appData', dir);
app.setPath('userData', dir);
app.setPath('sessionData', dir);
// Chromium releases profile files only after the parent process exits.
const wav = Buffer.alloc(16044);
wav.write('RIFF'); wav.writeUInt32LE(16036, 4); wav.write('WAVEfmt ', 8);
wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(16000, 28);
wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34);
wav.write('data', 36); wav.writeUInt32LE(16000, 40);
const folder = path.join(dir,'library');
fs.mkdirSync(folder);
fs.writeFileSync(path.join(folder, 'Тишина.wav'),wav);
fs.writeFileSync(path.join(dir, 'config.json'),JSON.stringify({
  volume: 0.125, settings: { equalizer: { enabled: true, gains: [-6,0,0,0,0,0,0,0,0,0] } },
  library: {musicFolder:folder,folders:[folder],autoCovers:false}
}));
const timer = setTimeout(() => { console.error('Timeout'); app.exit(1); }, 120000);
app.once('browser-window-created', (_, win) => {
  win.hide();
  win.webContents.setAudioMuted(true);
  const checkAudio = process.argv.includes('--audio');
  if (checkAudio) require('./test-audio.cjs').install(win, wav);
  win.webContents.once('did-finish-load', async () => {
    try {
      const result = await win.webContents.executeJavaScript('(' + (async (sites) => {
        for (let i=0; i<100 && !window.appController?.config; ++i) await new Promise(r=>setTimeout(r,50));
        if (!window.appController?.config || !window.localPlayer || !window.libraryUI) throw Error('UI initialization failed');
        for (let i=0; i<100 && !window.libraryUI?.tracks?.length; ++i) await new Promise(r=>setTimeout(r,50));
        const entries=await window.api.library.getTracks();
        const testConfig = await window.api.library.getConfig();
        testConfig.volume = 0.3;
        await window.api.library.saveConfig(testConfig);
        if ((await window.api.library.getConfig()).volume !== 0.3) throw Error('Configuration');
        const lists=await window.api.library.createPlaylist('Тест',[]);
        if (!lists[0]?.id || entries.length !== 1) throw Error('Invalid test library');
        await window.api.library.deletePlaylist(lists[0].id);
        window.bgVisualizer.updateLevels(performance.now());
        if (!Number.isFinite(window.bgVisualizer.energy)) throw Error('Visualizer');
        if (window.localPlayer.constructor.shuffleArray([0,1,2]).length !== 3) throw Error('Queue');
        const player=window.localPlayer;
        if (player.audio.volume !== 0.125 || player.eqFilters[0]?.gain.value !== -6) throw Error('Initial local audio settings');
        player.setQueue(entries,0);
        await player.audio.play();
        await new Promise(r=>setTimeout(r,200));
        if (!(player.audio.currentTime > 0) || player.audio.duration !== 1) throw Error('Playback');
        player.audio.pause();
        const ui=window.libraryUI;
        ui.tracks=Array.from({ length:5000 },(_,i)=>({ ...entries[0],id:String(i),title:'Трек '+i }));
        ui.renderTracks();
        const rendered=document.querySelectorAll('#library-tracks-tbody .track-row').length;
        if (rendered > 80 || rendered < 1) throw Error('Too many rows ' + rendered);
        const scroller=document.querySelector('.library-view');scroller.scrollTop=scroller.scrollHeight;
        ui.paintTrackRows();
        if (!document.querySelector('#library-tracks-tbody [data-id="4999"]')) throw Error('End of library');
        ui.searchQuery='трек 4567';
        ui.renderTracks();
        if (ui.getFilteredTracks().length !== 1 || ui.getFilteredTracks()[0].id!=='4567') throw Error('Search');
        ui.tracks=entries;
        ui.searchQuery='';
        ui.renderTracks();
        const services=[];
        for (const service of sites) {
          const view = document.getElementById('wv-'+service);
          const outcome = new Promise(resolve=>{
            const timer=setTimeout(()=>resolve('timeout'),30000);
            view.addEventListener('dom-ready',async()=>{
              const ok = await view.executeJavaScript('window.musicHubBridge ? location.hostname : null').catch(()=>null);
              const correctOutput = view.isAudioMuted() === (service === 'spotify');
              clearTimeout(timer);
              resolve(correctOutput && ok || 'failed');
            },{once:true});
          });
          window.appController.switchTab(service);
          services.push([service,await outcome]);
        }
        return {library:true,player:true,rendered,services};
      }).toString() + ')(' + JSON.stringify(checkAudio || process.argv.includes('--offline') ? [] : ['soundcloud','yandex','spotify']) + ')');
      if (checkAudio) result.audio = await require('./test-audio.cjs').run(win);
      fs.writeFileSync(path.join(dir,'result.json'),JSON.stringify(result));
      clearTimeout(timer);
      const hosts = {soundcloud:'soundcloud.com', yandex:'music.yandex.ru', spotify:'open.spotify.com'};
      if (result.services.every(([service,value]) => value === hosts[service])) {
        fs.writeFileSync(path.join(dir,'checks-passed'),'ok');
      }
      app.quit();
    } catch (e) { console.error(e); app.exit(1); }
  });
});
const packaged = process.argv.includes('--packaged');
require(packaged ? path.resolve(process.env.SHARMANKA_TEST_BUILD || 'dist/rust-preview', 'win-unpacked/resources/app.asar/main.js') : '../main.js');
