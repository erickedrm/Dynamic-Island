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

  let media = {
    active: false,
    title: '',
    artist: '',
    app: '',
    playing: false,
    thumb: null,
  };
  let lastTrackKey = '';
  let onChangeCallback = null;
  let onAlertCallback = null;
  let onCmdCallback = null;

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;');
  }

  function setMedia(next, { silent = false } = {}) {
    media = next || media;
    const key = `${media.title}::${media.artist}`;
    const trackChanged = media.active && media.title && key !== lastTrackKey;

    if (media.active && media.title) {
      lastTrackKey = key;
    } else if (!media.active) {
      lastTrackKey = '';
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
  }

  function init({ onChange, onAlert, onCommand }) {
    onChangeCallback = onChange;
    onAlertCallback = onAlert;
    onCmdCallback = onCommand;
  }

  window.IslandRegistry.register({
    id: 'music',
    priority: 10,
    isCompactActive: () => Boolean(media.active),
    isPlaying,
    setMedia,
    renderCompact,
    renderExpanded,
    bindEvents,
    init,
  });
})();
