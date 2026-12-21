(() => {
  const NOTE_SVG = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`;
  const PREV_SVG = `<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M6 6h2v12H6zm3.5 6 8.5 6V6z"/></svg>`;
  const NEXT_SVG = `<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><path d="M16 6h2v12h-2zm-10 12 8.5-6L6 6z"/></svg>`;
  const PLAY_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>`;
  const PAUSE_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor"><path d="M6 5h4v14H6zm8 0h4v14h-4z"/></svg>`;

  const EQ_BARS_HTML = `
    <span class="eq-bar"></span>
    <span class="eq-bar"></span>
    <span class="eq-bar"></span>
    <span class="eq-bar"></span>
  `;

  const SQUIGGLY_PATH = (() => {
    const parts = ['M 0 7 Q 4 3.2, 8 7'];
    for (let x = 16; x <= 384; x += 8) {
      parts.push(`T ${x} 7`);
    }
    return parts.join(' ');
  })();

  let media = {
    active: false,
    title: '',
    artist: '',
    app: '',
    playing: false,
    thumb: null,
    positionMs: 0,
    durationMs: 0,
    timelineUpdatedMs: 0,
    canSeek: false,
  };
  let lastTrackKey = '';
  let isScrubbing = false;
  let scrubPosMs = 0;
  let progressTimer = null;
  let tickerActive = false;
  let tickerRoot = null;
  let progressEls = null;
  let onChangeCallback = null;
  let onAlertCallback = null;
  let onCmdCallback = null;
  let onSeekCallback = null;

  function formatDuration(ms) {
    const totalSec = Math.max(0, Math.floor((Number(ms) || 0) / 1000));
    const h = Math.floor(totalSec / 3600);
    const m = Math.floor((totalSec % 3600) / 60);
    const s = totalSec % 60;
    if (h > 0) {
      return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
    }
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  function getLivePositionMs() {
    const dur = Math.max(0, Number(media.durationMs) || 0);
    if (dur <= 0) return 0;
    if (isScrubbing) {
      return Math.max(0, Math.min(dur, scrubPosMs));
    }
    let pos = Math.max(0, Number(media.positionMs) || 0);
    if (media.playing && media.timelineUpdatedMs > 0) {
      const elapsed = Math.max(0, Date.now() - media.timelineUpdatedMs);
      pos += elapsed;
    }
    return Math.min(dur, pos);
  }

  function stopProgressTicker() {
    if (progressTimer) {
      clearInterval(progressTimer);
      progressTimer = null;
    }
  }

  function getProgressEls(root) {
    if (progressEls && progressEls.trackEl && (!root || root.contains(progressEls.trackEl))) {
      return progressEls;
    }
    if (!root) return null;
    const trackEl = root.querySelector('[data-squiggly-track]');
    if (!trackEl) {
      progressEls = null;
      return null;
    }
    progressEls = {
      trackEl,
      playedEl: root.querySelector('.squiggly-played'),
      unplayedEl: root.querySelector('.squiggly-unplayed'),
      thumbEl: root.querySelector('.squiggly-thumb'),
      curEl: root.querySelector('.music-time-cur'),
    };
    return progressEls;
  }

  function updateProgressDom(root) {
    if (media.durationMs <= 0) return;
    const els = getProgressEls(root);
    if (!els) return;
    const dur = media.durationMs;
    const pos = getLivePositionMs();
    const pct = Math.max(0, Math.min(100, (pos / dur) * 100));
    const pctStr = pct.toFixed(2);
    const remStr = (100 - pct).toFixed(2);

    if (els.playedEl) {
      els.playedEl.style.width = `max(0px, calc(${pctStr}% - 4px))`;
    }
    if (els.unplayedEl) {
      els.unplayedEl.style.width = `max(0px, calc(${remStr}% - 5px))`;
    }
    if (els.thumbEl) {
      els.thumbEl.style.left = `${pctStr}%`;
    }
    if (els.curEl) {
      els.curEl.textContent = formatDuration(pos);
    }
    if (els.trackEl) {
      els.trackEl.setAttribute('aria-valuenow', String(Math.round(pos / 1000)));
    }
  }

  function cancelScrub() {
    if (!isScrubbing) return;
    isScrubbing = false;
    if (progressEls && progressEls.trackEl) {
      progressEls.trackEl.classList.remove('is-scrubbing');
    }
    stopProgressTicker();
  }

  function syncProgressTicker(visibleExpandedHome, root) {
    tickerActive = Boolean(visibleExpandedHome);
    tickerRoot = root || tickerRoot;
    const shouldRun =
      tickerActive && media.active && media.playing && media.durationMs > 0 && !isScrubbing;
    if (shouldRun) {
      if (!progressTimer) {
        progressTimer = setInterval(() => {
          updateProgressDom(tickerRoot);
        }, 250);
      }
      updateProgressDom(tickerRoot);
    } else {
      stopProgressTicker();
    }
  }

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;');
  }

  function setMedia(next, { silent = false } = {}) {
    if (!next) return;
    media = {
      active: Boolean(next.active),
      title: next.title || '',
      artist: next.artist || '',
      app: next.app || '',
      playing: Boolean(next.playing),
      thumb: next.thumb || null,
      positionMs: Number(next.positionMs) || 0,
      durationMs: Number(next.durationMs) || 0,
      timelineUpdatedMs: Number(next.timelineUpdatedMs) || Date.now(),
      canSeek: Boolean(next.canSeek),
    };
    const key = `${media.title}::${media.artist}`;
    const trackChanged = media.active && media.title && key !== lastTrackKey;

    if (media.active && media.title) {
      lastTrackKey = key;
    } else if (!media.active) {
      lastTrackKey = '';
    }

    if (isScrubbing) {
      if (!media.active || media.durationMs <= 0) {
        isScrubbing = false;
      } else {
        return;
      }
    }

    if (onChangeCallback) onChangeCallback();

    if (!silent && trackChanged && onAlertCallback) {
      onAlertCallback({
        thumb: media.thumb,
        iconHtml: NOTE_SVG,
        title: media.title,
        subtitle: media.artist || media.app || 'Reproduciendo',
        duration: 2500,
      });
    }
  }

  function isPlaying() {
    return Boolean(media.active && media.playing);
  }

  function isValidThumb(src) {
    return typeof src === 'string' && src.startsWith('data:image/jpeg;base64,');
  }

  function renderThumb(cls) {
    if (isValidThumb(media.thumb)) {
      return `<img class="${cls}" src="${media.thumb}" alt="" />`;
    }
    return `<div class="${cls}">${NOTE_SVG}</div>`;
  }

  function renderCompact() {
    return `
      <div class="compact-group">
        ${renderThumb('mini-thumb')}
        <span class="mini-title">${esc(media.title || 'Música')}</span>
      </div>
      <div class="eq" aria-hidden="true">${EQ_BARS_HTML}</div>
    `;
  }

  function renderProgressRow() {
    if (media.durationMs <= 0) return '';
    const dur = media.durationMs;
    const pos = getLivePositionMs();
    const seekCls = media.canSeek ? 'is-seekable' : '';

    return `
      <div class="music-progress-row">
        <span class="music-time music-time-cur">${formatDuration(pos)}</span>
        <div
          class="squiggly-track ${seekCls}"
          data-squiggly-track="1"
          role="slider"
          aria-label="Progreso de reproducción"
          aria-valuemin="0"
          aria-valuemax="${Math.round(dur / 1000)}"
          aria-valuenow="${Math.round(pos / 1000)}"
        >
          <div class="squiggly-unplayed"></div>
          <div class="squiggly-played">
            <svg class="squiggly-wave-svg" width="384" height="14" viewBox="0 0 384 14" aria-hidden="true">
              <g class="squiggly-amp">
                <path class="squiggly-path" d="${SQUIGGLY_PATH}" vector-effect="non-scaling-stroke" />
              </g>
            </svg>
          </div>
          <div class="squiggly-thumb"></div>
        </div>
        <span class="music-time music-time-dur">${formatDuration(dur)}</span>
      </div>
    `;
  }

  function renderExpanded() {
    if (!media.active) {
      return `
        <div class="music-empty">
          <div class="mini-thumb">${NOTE_SVG}</div>
          <span>Sin reproducción activa en Windows</span>
        </div>
      `;
    }

    return `
      <div class="music-card">
        <div class="music-card-top">
          ${renderThumb('music-cover')}
          <div class="music-meta">
            <div class="music-title">${esc(media.title || 'Sin título')}</div>
            <div class="music-artist">${esc(media.artist || 'Artista desconocido')}</div>
            <div class="music-app-row">
              ${media.app ? `<span class="music-app">${esc(media.app)}</span>` : ''}
              <div class="eq eq-mini" aria-hidden="true">${EQ_BARS_HTML}</div>
            </div>
          </div>
          <div class="music-controls">
            <button class="ctrl-btn" data-media-cmd="prev" title="Anterior">${PREV_SVG}</button>
            <button class="ctrl-btn primary" data-media-cmd="toggle" title="${
              media.playing ? 'Pausar' : 'Reproducir'
            }">${media.playing ? PAUSE_SVG : PLAY_SVG}</button>
            <button class="ctrl-btn" data-media-cmd="next" title="Siguiente">${NEXT_SVG}</button>
          </div>
        </div>
        ${renderProgressRow()}
      </div>
    `;
  }

  function bindEvents(root) {
    root.querySelectorAll('[data-media-cmd]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const cmd = btn.getAttribute('data-media-cmd');
        if (cmd && onCmdCallback) onCmdCallback(cmd);
      });
    });

    progressEls = null;
    const els = getProgressEls(root);
    const track = els ? els.trackEl : null;
    if (track && media.durationMs > 0) {
      updateProgressDom(root);
    }
    if (track && media.canSeek && media.durationMs > 0) {
      const calcMsFromEvent = (e) => {
        const rect = track.getBoundingClientRect();
        if (rect.width <= 0) return 0;
        const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
        return Math.round(ratio * media.durationMs);
      };

      track.addEventListener('click', (e) => e.stopPropagation());

      track.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        isScrubbing = true;
        scrubPosMs = calcMsFromEvent(e);
        track.classList.add('is-scrubbing');
        stopProgressTicker();
        if (typeof track.setPointerCapture === 'function') {
          try {
            track.setPointerCapture(e.pointerId);
          } catch (_) {}
        }
        updateProgressDom(root);
      });

      track.addEventListener('pointermove', (e) => {
        if (!isScrubbing) return;
        e.stopPropagation();
        scrubPosMs = calcMsFromEvent(e);
        updateProgressDom(root);
      });

      const finishScrub = (e, commit) => {
        if (!isScrubbing) return;
        e.stopPropagation();
        const targetMs = commit ? calcMsFromEvent(e) : scrubPosMs;
        isScrubbing = false;
        track.classList.remove('is-scrubbing');
        if (typeof track.releasePointerCapture === 'function') {
          try {
            track.releasePointerCapture(e.pointerId);
          } catch (_) {}
        }
        if (commit) {
          media.positionMs = targetMs;
          media.timelineUpdatedMs = Date.now();
          if (onSeekCallback) onSeekCallback(targetMs);
        }
        updateProgressDom(root);
        syncProgressTicker(tickerActive, root);
      };

      track.addEventListener('pointerup', (e) => finishScrub(e, true));
      track.addEventListener('pointercancel', (e) => finishScrub(e, false));
    }
  }

  function init({ onChange, onAlert, onCommand, onSeek }) {
    onChangeCallback = onChange;
    onAlertCallback = onAlert;
    onCmdCallback = onCommand;
    onSeekCallback = onSeek;
  }

  window.IslandRegistry.register({
    id: 'music',
    priority: 10,
    isCompactActive: () => Boolean(media.active),
    isPlaying,
    isScrubbing: () => isScrubbing,
    cancelScrub,
    setMedia,
    syncProgressTicker,
    renderCompact,
    renderExpanded,
    bindEvents,
    init,
  });
})();
