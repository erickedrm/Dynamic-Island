(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const islandEl = document.getElementById('island');
  const compactSlot = document.getElementById('compact-slot');
  const alertSlot = document.getElementById('alert-slot');
  const expandedSlot = document.getElementById('expanded-slot');

  const sysMod = window.IslandRegistry.getById('system');
  const musicMod = window.IslandRegistry.getById('music');
  const timerMod = window.IslandRegistry.getById('timer');

  const TARGET_HITBOX = {
    'mode-idle': { left: 152, top: 8, right: 268, bottom: 38 },
    'mode-music': { left: 112, top: 8, right: 308, bottom: 40 },
    'mode-timer': { left: 133, top: 8, right: 287, bottom: 40 },
    'mode-dual': { left: 88, top: 8, right: 332, bottom: 40 },
    alert: { left: 62, top: 8, right: 358, bottom: 54 },
    expanded: { left: 26, top: 8, right: 394, bottom: 192 },
  };

  let expandMode = 'hover'; // 'hover' | 'click'
  let uiState = 'compact'; // 'compact' | 'expanded' | 'alert'
  let compactModeClass = 'mode-idle';
  let isHidden = false;
  let hoverOpenTimer = null;
  let hoverCloseTimer = null;
  let alertTimer = null;
  let activeAlert = null;
  let lastHitbox = null;

  function clearHoverTimers() {
    if (hoverOpenTimer) {
      clearTimeout(hoverOpenTimer);
      hoverOpenTimer = null;
    }
    if (hoverCloseTimer) {
      clearTimeout(hoverCloseTimer);
      hoverCloseTimer = null;
    }
  }

  function sendHitbox(box) {
    if (!box) return;
    const next = {
      left: Math.round(box.left),
      top: Math.round(box.top),
      right: Math.round(box.right),
      bottom: Math.round(box.bottom),
    };
    if (
      lastHitbox &&
      lastHitbox.left === next.left &&
      lastHitbox.top === next.top &&
      lastHitbox.right === next.right &&
      lastHitbox.bottom === next.bottom
    ) {
      return;
    }
    lastHitbox = next;
    invoke('set_hitbox', next).catch(() => {});
  }

  function syncHitboxFromDom() {
    const rect = islandEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    sendHitbox(rect);
  }

  function sendTargetHitbox() {
    if (uiState === 'expanded') {
      sendHitbox(TARGET_HITBOX.expanded);
    } else if (uiState === 'alert') {
      sendHitbox(TARGET_HITBOX.alert);
    } else {
      sendHitbox(TARGET_HITBOX[compactModeClass] || TARGET_HITBOX['mode-idle']);
    }
  }

  function setUiState(next) {
    if (uiState === next) return;
    uiState = next;
    invoke('set_expanded', { expanded: uiState === 'expanded' }).catch(() => {});
    updateClasses();
    sendTargetHitbox();
  }

  function showAlert(payload) {
    if (uiState === 'expanded' || isHidden) return;
    activeAlert = payload;
    if (alertTimer) clearTimeout(alertTimer);
    renderAlert();
    setUiState('alert');
    alertTimer = setTimeout(() => {
      alertTimer = null;
      if (uiState === 'alert') {
        setUiState('compact');
      }
    }, payload.duration || 2500);
  }

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;');
  }

  function isValidThumb(src) {
    return typeof src === 'string' && src.startsWith('data:image/jpeg;base64,');
  }

  function renderCompact() {
    const musicActive = musicMod.isCompactActive();
    const timerActive = timerMod.isCompactActive();

    if (musicActive && timerActive) {
      compactModeClass = 'mode-dual';
      compactSlot.innerHTML = `
        <div class="compact-row">
          <div class="compact-group">${musicMod.renderCompact()}</div>
          <span class="compact-divider"></span>
          ${timerMod.renderCompact()}
        </div>
      `;
    } else if (musicActive) {
      compactModeClass = 'mode-music';
      compactSlot.innerHTML = `<div class="compact-row">${musicMod.renderCompact()}</div>`;
    } else if (timerActive) {
      compactModeClass = 'mode-timer';
      compactSlot.innerHTML = `<div class="compact-row is-centered">${timerMod.renderCompact()}</div>`;
    } else {
      compactModeClass = 'mode-idle';
      compactSlot.innerHTML = `<span class="idle-dot" aria-hidden="true"></span>`;
    }
  }

  function renderAlert() {
    if (!activeAlert) return;
    const iconPart = isValidThumb(activeAlert.thumb)
      ? `<img class="alert-icon" src="${activeAlert.thumb}" alt="" />`
      : `<div class="alert-icon">${activeAlert.iconHtml || esc(activeAlert.iconText || '•')}</div>`;

    alertSlot.innerHTML = `
      <div class="alert-row">
        ${iconPart}
        <div class="alert-text">
          <div class="alert-title">${esc(activeAlert.title)}</div>
          <div class="alert-sub">${esc(activeAlert.subtitle)}</div>
        </div>
      </div>
    `;
  }

  function renderExpanded() {
    expandedSlot.innerHTML = `
      <div class="expanded-wrap">
        <div class="exp-header">
          <div class="exp-header-left">${sysMod.renderHeaderLeft()}</div>
          <button class="btn-close" id="btn-collapse" title="Cerrar">✕</button>
        </div>
        ${musicMod.renderExpanded()}
        ${timerMod.renderExpanded()}
      </div>
    `;

    musicMod.bindEvents(expandedSlot);
    timerMod.bindEvents(expandedSlot);

    const closeBtn = document.getElementById('btn-collapse');
    if (closeBtn) {
      closeBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        clearHoverTimers();
        setUiState('compact');
      });
    }
  }

  function updateClasses() {
    islandEl.classList.remove(
      'state-compact',
      'state-expanded',
      'state-alert',
      'mode-idle',
      'mode-music',
      'mode-timer',
      'mode-dual'
    );
    islandEl.classList.add(`state-${uiState}`, compactModeClass);
    islandEl.classList.toggle('is-playing', musicMod.isPlaying());
    islandEl.classList.toggle('has-timer', timerMod.isCompactActive());
    islandEl.classList.toggle('is-hidden', isHidden);
  }

  // Re-render slots ONLY when underlying data changes (never on open/close state flips)
  function renderData() {
    renderCompact();
    renderExpanded();
    updateClasses();
    sendTargetHitbox();
  }

  // Block browser context menu and dropped files/links from navigating WebView2
  document.addEventListener('contextmenu', (e) => e.preventDefault());
  document.addEventListener('dragover', (e) => e.preventDefault());
  document.addEventListener('drop', (e) => e.preventDefault());

  // Click on compact/alert expands (works in both modes, essential in click mode)
  islandEl.addEventListener('click', () => {
    if (uiState !== 'expanded') {
      clearHoverTimers();
      if (alertTimer) {
        clearTimeout(alertTimer);
        alertTimer = null;
      }
      setUiState('expanded');
    }
  });

  // Refine exact hitbox once the spring transition finishes
  islandEl.addEventListener('transitionend', (e) => {
    if (e.target === islandEl && (e.propertyName === 'width' || e.propertyName === 'height')) {
      syncHitboxFromDom();
    }
  });

  // Initialize modules
  const onChange = () => renderData();
  sysMod.init({ onChange });
  musicMod.init({
    onChange,
    onAlert: showAlert,
    onCommand: (cmd) => invoke('media_command', { cmd }).catch(() => {}),
  });
  timerMod.init({
    onChange,
    onTick: () => timerMod.updateTickDom(islandEl),
    onAlert: showAlert,
  });

  async function bootstrap() {
    await listen('island://hover', ({ payload: inside }) => {
      if (expandMode !== 'hover' || isHidden) return;

      if (inside) {
        if (hoverCloseTimer) {
          clearTimeout(hoverCloseTimer);
          hoverCloseTimer = null;
        }
        if (uiState !== 'expanded' && !hoverOpenTimer) {
          hoverOpenTimer = setTimeout(() => {
            hoverOpenTimer = null;
            if (alertTimer) {
              clearTimeout(alertTimer);
              alertTimer = null;
            }
            setUiState('expanded');
          }, 140);
        }
      } else {
        if (hoverOpenTimer) {
          clearTimeout(hoverOpenTimer);
          hoverOpenTimer = null;
        }
        if (uiState === 'expanded' && !hoverCloseTimer) {
          hoverCloseTimer = setTimeout(() => {
            hoverCloseTimer = null;
            setUiState('compact');
          }, 360);
        }
      }
    });

    await listen('island://outside-click', () => {
      if (uiState === 'expanded') {
        clearHoverTimers();
        setUiState('compact');
      }
    });

    await listen('island://visibility', ({ payload: visible }) => {
      isHidden = !visible;
      sysMod.setVisible(visible);
      if (!visible) {
        clearHoverTimers();
        if (alertTimer) {
          clearTimeout(alertTimer);
          alertTimer = null;
        }
        uiState = 'compact';
        invoke('set_expanded', { expanded: false }).catch(() => {});
        updateClasses();
      } else {
        timerMod.syncWallClock();
        renderData();
      }
    });

    await listen('media://update', ({ payload }) => {
      musicMod.setMedia(payload);
    });

    await listen('config://update', ({ payload }) => {
      if (payload && payload.expandMode) {
        expandMode = payload.expandMode;
        clearHoverTimers();
      }
      if (payload && payload.timerPresets) {
        timerMod.setPresets(payload.timerPresets);
      }
      renderData();
    });

    try {
      const init = await invoke('get_initial_state');
      if (init?.config) {
        expandMode = init.config.expandMode || 'hover';
        timerMod.setPresets(init.config.timerPresets);
      }
      if (init?.media) {
        musicMod.setMedia(init.media, { silent: true });
      }
    } catch (_) {
      // Fallback to defaults if initial invoke fails
    }

    renderData();
    requestAnimationFrame(syncHitboxFromDom);
  }

  bootstrap();
})();
