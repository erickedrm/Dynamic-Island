(() => {
  let awake = false;
  let privacy = {
    micActive: false,
    camActive: false,
    micApp: '',
    camApp: '',
    micMuted: false,
    hasMic: true,
  };
  let onChangeCallback = null;
  let onAlertCallback = null;

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;');
  }

  function setAwake(next) {
    const val = Boolean(next);
    if (awake === val) return;
    awake = val;
    if (onChangeCallback) onChangeCallback();
  }

  function setPrivacy(next) {
    if (!next) return;
    const prev = privacy;
    privacy = next;
    if (onChangeCallback) onChangeCallback();

    if (!prev.camActive && next.camActive && onAlertCallback) {
      onAlertCallback({
        iconText: '📷',
        title: 'Cámara activa',
        subtitle: next.camApp || 'En uso',
        duration: 2400,
      });
    } else if (!prev.micActive && next.micActive && onAlertCallback) {
      onAlertCallback({
        iconText: '🎙️',
        title: 'Micrófono activo',
        subtitle: next.micApp || 'En uso',
        duration: 2400,
      });
    }
  }

  function hasCompactIndicators(shelfCount) {
    return Boolean(privacy.micActive || privacy.camActive || awake || shelfCount > 0);
  }

  function renderCompactIndicators(shelfCount) {
    const parts = [];
    if (privacy.camActive) {
      parts.push(`<span class="status-dot dot-cam" title="Cámara en uso"></span>`);
    }
    if (privacy.micActive) {
      const cls = privacy.micMuted ? 'dot-muted' : 'dot-mic';
      parts.push(`<span class="status-dot ${cls}" title="Micrófono en uso"></span>`);
    } else if (privacy.micMuted && privacy.hasMic) {
      parts.push(`<span class="status-dot dot-muted" title="Micrófono silenciado"></span>`);
    }
    if (awake) {
      parts.push(`<span class="compact-badge badge-awake" title="Modo Café activo">☕</span>`);
    }
    if (shelfCount > 0) {
      parts.push(`<span class="compact-badge badge-shelf" title="Archivos en estante">📎${shelfCount}</span>`);
    }
    return parts.join('');
  }

  function renderHeaderActions() {
    const micBtn = privacy.hasMic
      ? `<button class="hdr-pill ${privacy.micMuted ? 'is-muted' : ''} ${
          privacy.micActive && !privacy.micMuted ? 'is-live' : ''
        }" id="btn-mic-mute" title="${
          privacy.micMuted ? 'Activar micrófono' : 'Silenciar micrófono global'
        }">${privacy.micMuted ? '🔇' : '🎙️'}</button>`
      : '';

    const awakeBtn = `<button class="hdr-pill ${
      awake ? 'is-awake' : ''
    }" id="btn-awake" title="Modo Café: mantener pantalla despierta">☕</button>`;

    return `${micBtn}${awakeBtn}`;
  }

  function renderPrivacyBanner() {
    if (!privacy.micActive && !privacy.camActive) return '';
    const labels = [];
    if (privacy.camActive) {
      labels.push(`📷 ${esc(privacy.camApp || 'App')} usando cámara`);
    }
    if (privacy.micActive) {
      const stateTxt = privacy.micMuted ? ' (silenciado)' : '';
      labels.push(`🎙️ ${esc(privacy.micApp || 'App')} usando mic${stateTxt}`);
    }
    return `<div class="privacy-banner">${labels.join(' · ')}</div>`;
  }

  function bindHeaderEvents(root, invoke) {
    const micBtn = root.querySelector('#btn-mic-mute');
    if (micBtn) {
      micBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        invoke('toggle_mic_mute').catch(() => {});
      });
    }
    const awakeBtn = root.querySelector('#btn-awake');
    if (awakeBtn) {
      awakeBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        invoke('toggle_awake').catch(() => {});
      });
    }
  }

  function init({ onChange, onAlert }) {
    onChangeCallback = onChange;
    onAlertCallback = onAlert;
  }

  window.IslandRegistry.register({
    id: 'system',
    priority: 5,
    isCompactActive: () => false,
    init,
    setVisible: () => {},
    setAwake,
    setPrivacy,
    isAwake: () => awake,
    getPrivacy: () => privacy,
    hasCompactIndicators,
    renderCompactIndicators,
    renderHeaderActions,
    renderPrivacyBanner,
    bindHeaderEvents,
  });
})();
