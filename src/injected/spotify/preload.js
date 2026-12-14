const { contextBridge, ipcRenderer } = require('electron');

if (process.isMainFrame && location.origin === 'https://open.spotify.com') {
  const playbackEvent = 'sharmanka:spotify-playback';
  window.addEventListener(playbackEvent, ({ detail }) => {
    ipcRenderer.sendToHost('spotify:playback', detail.event, detail.data);
  });
  contextBridge.executeInMainWorld({ func: installPlaybackBridge, args: [playbackEvent] });
  hideSpotifyPromotions();
}

function hideSpotifyPromotions() {
  const header = '#global-nav-bar, [data-testid="global-nav-bar"]';
  const headerLabels = /^(?:premium|explore premium|try premium|upgrade(?: to premium)?|install app|install spotify|download(?: the)? app|узнать больше о premium|попробовать premium|перейти на premium|установить приложение|скачать приложение)$/iu;
  const headerActions = '[data-testid="download-app-button"], [data-testid="install-app-button"], [data-testid="upgrade-button"], [data-testid="premium-button"], a[href^="https://www.spotify.com/"][href*="/premium"], a[href^="https://www.spotify.com/"][href*="/download"]';
  const modals = 'dialog[open], [role="dialog"], [role="alertdialog"], [aria-modal="true"], .GenericModal';
  const closeLabel = /^(?:закрыть|нет,? спасибо|не сейчас|close|dismiss|no(?:,? thanks)|not now)$/iu;
  const trialOffer = /(?:\$\s*0\b|\b0\s*[₽€£]|бесплатно|пробн[а-яё]* период|free trial|months? free|for free)/iu;
  const tipsTitle = /^(?:с чего начать|get(?:ting)? started)$/iu;
  const tipsContent = /(?:больше подсказок|more tips)/iu;
  const attempted = new WeakSet();
  let framePending = false;

  const matchesLabel = (control, pattern) => [control.getAttribute('aria-label'), control.textContent]
    .some(text => text && pattern.test(text.trim().replace(/\s+/g, ' ')));

  function update() {
    framePending = false;
    for (const nav of document.querySelectorAll(header)) {
      for (const control of nav.querySelectorAll('a, button, [role="button"]')) {
        control.toggleAttribute('data-sharmanka-spotify-promo', control.matches(headerActions) || matchesLabel(control, headerLabels));
      }
    }

    const tips = new Set();
    for (const heading of document.querySelectorAll('h1, h2, h3, [role="heading"]')) {
      if (!matchesLabel(heading, tipsTitle)) continue;
      const view = heading.closest('#main-view, #Desktop_LeftSidebar_Id, #Desktop_PanelContainer_Id, main, aside');
      if (!view) continue;
      const section = heading.closest('section, [role="region"]');
      const boundary = section && section !== view && view.contains(section) ? section.parentElement : view;
      for (let block = heading.parentElement; block && block !== boundary; block = block.parentElement) {
        if (!tipsContent.test(block.textContent)) continue;
        tips.add(block);
        block.setAttribute('data-sharmanka-spotify-tips', '');
        break;
      }
    }
    for (const block of document.querySelectorAll('[data-sharmanka-spotify-tips]')) {
      if (!tips.has(block)) block.removeAttribute('data-sharmanka-spotify-tips');
    }

    for (const dialog of document.querySelectorAll(modals)) {
      const text = dialog.textContent;
      if (attempted.has(dialog) || !/\bpremium\b/i.test(text) || !trialOffer.test(text)) continue;
      const close = Array.from(dialog.querySelectorAll('button, [role="button"]')).find(control => matchesLabel(control, closeLabel));
      if (close) {
        attempted.add(dialog);
        close.click();
        setTimeout(() => attempted.delete(dialog), 1000);
      }
    }
  }

  new MutationObserver(() => {
    if (framePending) return;
    framePending = true;
    requestAnimationFrame(update);
  }).observe(document, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
    attributeFilter: ['aria-label', 'aria-modal', 'data-testid', 'href', 'open', 'role']
  });
  update();
}

function installPlaybackBridge(playbackEvent) {
  const byTestId = (name, root = document) => root.querySelector(`[data-testid="${name}"]`);
  const button = (name) => byTestId(`control-button-${name}`);
  const mediaSession = navigator.mediaSession;
  const handlers = new Map();
  let activeMedia;
  let volume = 1; // Only the captured, equalized signal reaches the speakers.
  let audioReady = false;
  let preparing;
  let previousTrack;
  let previousState;
  let previousProgress;
  let previousModes;
  let previousLiked;
  let playlistLike;
  let adPlaying = false;
  let observedPlayer;

  const report = (event, data) => window.dispatchEvent(new CustomEvent(playbackEvent, { detail: { event, data } }));

  if (mediaSession?.setActionHandler) {
    const setActionHandler = mediaSession.setActionHandler.bind(mediaSession);
    mediaSession.setActionHandler = (action, handler) => {
      setActionHandler(action, handler);
      if (handler) handlers.set(action, handler);
      else handlers.delete(action);
    };
  }

  function hasPlayback() {
    if (mediaSession?.playbackState === 'playing') return true;
    if (activeMedia && !activeMedia.paused && !activeMedia.ended) return true;
    return /^(pause|приостановить|пауза)$/i.test(button('playpause')?.getAttribute('aria-label') || '');
  }

  function readSeconds(text) {
    const time = text?.trim().replace(/^−/, '-');
    if (!/^-?\d+(?::\d{2}){1,2}$/.test(time || '')) return null;
    const seconds = time.replace(/^-/, '').split(':').reduce((total, part) => total * 60 + Number(part), 0);
    return time.startsWith('-') ? -seconds : seconds;
  }

  function getSeekSlider() {
    const bar = byTestId('playback-progressbar');
    return bar?.matches('input[type="range"]') ? bar : bar?.querySelector('input[type="range"]');
  }

  function readTimeline() {
    const durationLabel = byTestId('playback-duration');
    const durationMs = Number(getSeekSlider()?.max);
    const positionMs = Number(durationLabel?.dataset.testPosition);
    const position = Number.isFinite(positionMs) ? positionMs / 1000 :
      (readSeconds(byTestId('playback-position')?.textContent) ?? activeMedia?.currentTime ?? 0);
    const labelSeconds = readSeconds(durationLabel?.textContent);
    const duration = durationMs > 0 ? durationMs / 1000 :
      (labelSeconds !== null ? (labelSeconds < 0 ? position - labelSeconds : labelSeconds) : activeMedia?.duration);
    return { position, duration };
  }

  function setSliderValue(slider, value) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(slider, String(value));
    slider.dispatchEvent(new Event('input', { bubbles: true }));
    slider.dispatchEvent(new Event('change', { bubbles: true }));
  }

  const shuffleLabel = /(?:shuffle|перемеш|вразнобой|случайн[а-яё]*\s+поряд)/iu;

  function getModeButton(name) {
    const controls = byTestId('player-controls') || byTestId('now-playing-bar');
    if (!controls) return null;
    const exact = byTestId(`control-button-${name}`, controls);
    if (exact || name !== 'shuffle') return exact;

    // Spotify's Smart Shuffle variant has no data-testid in the player toolbar.
    const buttons = Array.from(controls.querySelectorAll('button'));
    const labelled = buttons.find(control => shuffleLabel.test(control.getAttribute('aria-label') || ''));
    if (labelled) return labelled;

    // A translated Smart Shuffle label may also include the current playlist name.
    if (buttons[1]?.dataset.testid === 'control-button-skip-back' && buttons[2]?.dataset.testid === 'control-button-playpause') {
      return buttons[0];
    }
    return null;
  }

  function canUseMode(control) {
    return Boolean(control && !adPlaying && !control.disabled && control.getAttribute('aria-disabled') !== 'true');
  }

  function reportModes() {
    const shuffle = getModeButton('shuffle');
    const repeat = getModeButton('repeat');
    const shuffleChecked = shuffle?.getAttribute('aria-checked') ?? shuffle?.getAttribute('aria-pressed');
    const repeatChecked = repeat?.getAttribute('aria-checked');
    const modes = {
      // Current Smart Shuffle button marks both shuffle modes with its active-dot class.
      shuffle: shuffleChecked === 'true' || shuffleChecked === 'mixed' || Boolean(shuffle?.matches('.encore-internal-color-text-bright-accent, .r6ln03MyJ_KQL0GuU6Kf')),
      repeat: repeatChecked === 'mixed' ? 'one' : repeatChecked === 'true' ? 'all' : 'none',
      canShuffle: canUseMode(shuffle),
      canRepeat: canUseMode(repeat)
    };
    const key = JSON.stringify(modes);
    if (key === previousModes) return;
    previousModes = key;
    report('modes', modes);
  }

  function toggleShuffle() {
    const control = getModeButton('shuffle');
    if (!canUseMode(control)) return;
    control.click();
    if (control.dataset.testid === 'control-button-shuffle') return;

    // Some Spotify accounts expose a menu first. Selecting the current item
    // turns shuffle off; selecting the first item enables normal shuffle.
    setTimeout(() => {
      const options = Array.from(document.querySelectorAll('[role="menuitemradio"]'))
        .filter(item => canUseMode(item) && (shuffleLabel.test(item.getAttribute('aria-label') || '') || shuffleLabel.test(item.textContent)));
      const selected = options.find(item => item.getAttribute('aria-checked') === 'true') || options[0];
      selected?.click();
    }, 30);
  }

  const adMarker = '[data-testadtype="ad-type-ad"], [data-context-item-type="ad"], [data-testid="ad-controls"], [data-testid="context-item-info-ad-subtitle"]';
  const panelSelector = '#Desktop_PanelContainer_Id, .Root__right-sidebar, [data-testid="right-sidebar"], [data-npv-root], [data-testid="now-playing-view"], [data-testid="NPV_Panel_OpenDiv"]';
  const breakHeading = /воспроизведение продолжится|music will resume|your music will resume|playback will resume/iu;
  const breakCountdown = /до окончания перерыва|time left in (?:the )?break|ad break ends in/iu;
  const adNumber = /(?:объявление|реклама|advertisement|\bad)\s*[•·:–-]?\s*\d+\s*(?:из|of|\/)\s*\d+/iu;
  const desktopPromo = /скачай(?:те)? spotify для windows|download spotify for windows/iu;
  let observedPanel;
  let releaseTimer;

  function setAd(next) {
    if (next === adPlaying) return;
    adPlaying = next;
    report('ad', { isAd: next });
  }

  function reportAd() {
    const panel = observedPanel;
    const text = panel?.textContent?.replace(/\s+/g, ' ') || '';
    const panelBreak = Boolean(panel?.querySelector(adMarker)) ||
      (adNumber.test(text) && (breakHeading.test(text) || breakCountdown.test(text))) ||
      (breakHeading.test(text) && breakCountdown.test(text));
    const promo = desktopPromo.test(text) && /скачай(?:те)? бесплатное приложение|download (?:the )?free app/iu.test(text);
    panel?.toggleAttribute('data-sharmanka-spotify-interruption', panelBreak || promo);
    const isAd = panelBreak || observedPlayer?.matches(adMarker) || observedPlayer?.querySelector(adMarker);
    if (isAd) {
      clearTimeout(releaseTimer);
      releaseTimer = null;
      setAd(true);
    } else if (adPlaying && !releaseTimer) {
      // Spotify briefly removes both markers between spots in a single break.
      releaseTimer = setTimeout(() => {
        releaseTimer = null;
        setAd(false);
      }, 300);
    }
  }

  const adObserver = new MutationObserver(reportAd);

  const likedSongsLabel = /liked songs|любимые треки|любимых треков|понравившиеся треки/iu;
  const playlistLabel = /^(?:add to (?:a )?playlist|добавить в плейлист)$/iu;

  function getNowPlayingWidget() {
    return byTestId('now-playing-widget-v2') || byTestId('now-playing-widget');
  }

  function getTrackLink(widget) {
    return widget && (byTestId('context-item-link', widget) || widget.querySelector('a[href*="/track/"]'));
  }

  function getTrackKey(widget, link = getTrackLink(widget)) {
    if (!/^\/(?:intl-[^/]+\/)?(?:track|album)\//.test(link?.pathname || '')) return null;
    // The newer widget links to the album. Include the song name so tracks on
    // the same album still get distinct keys when a like command is in flight.
    return JSON.stringify([link.pathname, link.textContent.trim()]);
  }

  function getLikeControl(widget = getNowPlayingWidget()) {
    const link = getTrackLink(widget);
    const trackKey = getTrackKey(widget, link);
    if (adPlaying || observedPlayer?.querySelector(adMarker) || !trackKey) return null;
    const control = Array.from(widget.querySelectorAll('button')).find(button => {
      const label = button.getAttribute('aria-label') || '';
      return button.dataset.testid === 'add-button' || likedSongsLabel.test(label) || playlistLabel.test(label);
    });
    if (!canUseMode(control)) return null;
    const label = control.getAttribute('aria-label') || '';
    const checked = control.getAttribute('aria-checked') ?? control.getAttribute('aria-pressed');
    if (checked === 'false' || checked === 'true') {
      return { control, trackKey, liked: checked === 'true', playlist: checked === 'true' && playlistLabel.test(label) };
    }
    if (!likedSongsLabel.test(label)) return null;
    return { control, trackKey, liked: /^(?:remove|убрать|удалить)/iu.test(label), playlist: false };
  }

  function reportLike(widget) {
    const current = getLikeControl(widget);
    if (!current?.playlist || current.trackKey !== playlistLike?.trackKey) playlistLike = null;
    const liked = playlistLike?.liked ?? current?.liked ?? null;
    if (liked === previousLiked) return;
    previousLiked = liked;
    report('like', { liked });
  }

  function getPlaylistPicker() {
    return document.getElementById('curation-sheet-list')?.closest('form');
  }

  function getLikedSongsRow(picker) {
    return picker?.querySelector('[id="listrow-title-spotify:collection:tracks"], [id="spotify:collection:tracks"], [id="spotify:collection"]')
      ?.closest('[role="menuitemcheckbox"]') ?? Array.from(picker?.querySelectorAll('[role="menuitemcheckbox"]') ?? [])
        .find(item => /^(?:liked songs|любимые треки|понравившиеся треки)$/iu.test(item.getAttribute('aria-label')?.trim() || item.textContent.trim()));
  }

  async function toggleLike(trackKey) {
    const current = getLikeControl();
    if (!current || current.trackKey !== trackKey || getPlaylistPicker()) return;
    current.control.click();

    // Spotify's plus button may open a playlist picker.
    // Change only the Liked Songs row, even when the track is in other playlists.
    for (let attempt = 0; attempt < 40; attempt++) {
      await new Promise(resolve => setTimeout(resolve, 50));
      const next = getLikeControl();
      if (next?.trackKey !== trackKey) return;
      const picker = getPlaylistPicker();
      if (!picker && next.liked !== current.liked) return;
      const row = getLikedSongsRow(picker);
      if (!row || !canUseMode(row)) continue;
      const checked = row.getAttribute('aria-checked');
      if (checked !== 'true' && checked !== 'false') return;
      const selected = checked === 'false';
      row.click();
      // React can replace the row as the picker loads or moves it. Check the
      // current row and submit button in the same form before confirming.
      for (let attempt = 0; attempt < 20; attempt++) {
        await new Promise(resolve => setTimeout(resolve, 50));
        if (picker !== getPlaylistPicker() || getLikeControl()?.trackKey !== trackKey) return;
        const done = picker.querySelector('button[type="submit"]');
        if (!canUseMode(done) || getLikedSongsRow(picker)?.getAttribute('aria-checked') !== String(selected)) continue;
        done.click();
        playlistLike = { trackKey, liked: selected };
        reportLike();
        break;
      }
      return;
    }
  }

  function reportPlayback() {
    const widget = getNowPlayingWidget();
    // Restrict detection to the player so sponsored catalog items do not mute music.
    const player = byTestId('now-playing-bar') || widget;
    const panel = document.querySelector(panelSelector) ||
      Array.from(document.querySelectorAll('aside, [role="complementary"]')).find(el =>
        breakHeading.test(el.textContent) || desktopPromo.test(el.textContent));
    if (player !== observedPlayer || panel !== observedPanel) {
      adObserver.disconnect();
      observedPanel?.removeAttribute('data-sharmanka-spotify-interruption');
      observedPanel = panel;
      observedPlayer = player;
      for (const root of [player, panel]) {
        if (!root) continue;
        adObserver.observe(root, {
          childList: true,
          subtree: true,
          characterData: root === panel,
          attributes: true,
          attributeFilter: ['data-testadtype', 'data-context-item-type', 'data-testid']
        });
      }
      reportAd();
    }
    // Let Spotify finish the break. Never send a skip or seek, and keep the
    // last real track in the host instead of replacing it with an advertiser.
    if (adPlaying) {
      reportModes();
      return;
    }
    const metadata = mediaSession?.metadata;
    const trackLink = getTrackLink(widget);
    const artistLinks = widget ? Array.from(widget.querySelectorAll('a[href*="/artist/"]')) : [];
    const title = trackLink?.textContent.trim() || metadata?.title || '';
    if (title) {
      const artwork = widget && byTestId('cover-art-image', widget);
      const track = {
        title,
        artist: artistLinks.map(link => link.textContent.trim()).join(', ') || metadata?.artist || '',
        cover: artwork?.src || metadata?.artwork?.at(-1)?.src || null,
        trackKey: getTrackKey(widget, trackLink),
        permalink: trackLink?.href || null,
        artistUrl: artistLinks[0]?.href || null
      };
      const trackKey = JSON.stringify(track);
      if (trackKey !== previousTrack) {
        previousTrack = trackKey;
        report('track', track);
      }
    }

    const isPlaying = hasPlayback();
    if (isPlaying !== previousState) {
      previousState = isPlaying;
      report('state', { isPlaying });
    }
    reportModes();
    reportLike(widget);

    const { position, duration } = readTimeline();
    if (Number.isFinite(duration) && duration > 0) {
      const progressKey = `${position}:${duration}:${previousTrack}`;
      if (progressKey !== previousProgress) {
        previousProgress = progressKey;
        report('progress', { position, duration });
      }
    }
  }

  function rememberMedia(media) {
    if (media === activeMedia) return;
    activeMedia = media;
    media.volume = volume;
    media.addEventListener('play', reportPlayback);
  }

  // Spotify can play through a media element that is never inserted into the document.
  const play = HTMLMediaElement.prototype.play;
  const pause = HTMLMediaElement.prototype.pause;
  const cancelled = new WeakSet();
  HTMLMediaElement.prototype.pause = function (...args) {
    if (preparing) cancelled.add(this);
    return pause.apply(this, args);
  };
  HTMLMediaElement.prototype.play = async function (...args) {
    rememberMedia(this);
    // Don't lose the opening notes while Electron connects tab capture.
    // Muted previews and ads must still advance independently.
    if (!audioReady && !adPlaying && !this.muted && this instanceof HTMLAudioElement) {
      cancelled.delete(this);
      if (!preparing) {
        let finish;
        const ready = new Promise(resolve => { finish = resolve; });
        const timeout = setTimeout(() => finish(false), 10000);
        preparing = { finish, ready, timeout };
        report('prepareAudio', {});
      }
      const pending = preparing;
      const connected = await pending.ready;
      if (preparing === pending) preparing = null;
      clearTimeout(pending.timeout);
      if (!connected || cancelled.has(this)) throw new DOMException('Playback cancelled', 'AbortError');
    }
    return play.apply(this, args);
  };
  document.addEventListener('playing', ({ target }) => {
    if (target instanceof HTMLMediaElement) rememberMedia(target);
  }, true);

  window.musicHubBridge = {
    setAudioReady(ready) {
      audioReady = ready;
      preparing?.finish(ready);
    },
    pause() {
      if (!hasPlayback()) return;
      const pause = handlers.get('pause');
      if (pause) pause({ action: 'pause' });
      else if (button('playpause')) button('playpause').click();
      else activeMedia?.pause();
    },
    toggle() { button('playpause')?.click(); },
    next() { if (!adPlaying) button('skip-forward')?.click(); },
    prev() { if (!adPlaying) button('skip-back')?.click(); },
    toggleShuffle,
    toggleLike,
    toggleRepeat() {
      const control = getModeButton('repeat');
      if (canUseMode(control)) control.click();
    },
    seek(percentage) {
      if (adPlaying || !Number.isFinite(percentage)) return;
      const fraction = Math.min(100, Math.max(0, percentage)) / 100;
      const slider = getSeekSlider();
      if (slider?.disabled) return;
      if (Number(slider?.max) > 0) {
        const min = Number(slider.min);
        setSliderValue(slider, min + (Number(slider.max) - min) * fraction);
        return;
      }
      const { duration } = readTimeline();
      if (!Number.isFinite(duration) || duration <= 0) return;
      const seekTime = duration * fraction;
      const seek = handlers.get('seekto');
      if (seek) seek({ action: 'seekto', seekTime });
      else if (activeMedia?.seekable.length) activeMedia.currentTime = seekTime;
    },
    setVolume(value) {
      if (!Number.isFinite(value)) return;
      volume = Math.min(1, Math.max(0, value));
      if (activeMedia) activeMedia.volume = volume;
      const slider = document.querySelector('[data-testid="volume-bar"] input[type="range"], input[data-testid="volume-bar"][type="range"]');
      if (slider && !slider.disabled) {
        const min = slider.min === '' ? 0 : Number(slider.min);
        const max = slider.max === '' ? 100 : Number(slider.max);
        const target = min + volume * (max - min);
        setSliderValue(slider, target);
      }
    },
    navigateTo(url) {
      if (URL.canParse(url) && new URL(url).origin === location.origin) location.assign(url);
    }
  };

  setInterval(reportPlayback, 350);
}
