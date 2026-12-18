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

  let expandMode = 'hover'; // 'hover' | 'click'
  let uiState = 'compact'; // 'compact' | 'expanded' | 'alert'
  let isHidden = false;
  let hoverOpenTimer = null;
  let hoverCloseTimer = null;
  let alertTimer = null;
  let activeAlert = null;
  let lastHitbox = null;
  let hitboxRafPending = false;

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

  function syncHitbox() {
    const rect = islandEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const next = {
      left: Math.round(rect.left),
      top: Math.round(rect.top),
      right: Math.round(rect.right),
      bottom: Math.round(rect.bottom),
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

  function scheduleHitboxSync() {
    if (hitboxRafPending) return;
    hitboxRafPending = true;
    requestAnimationFrame(() => {
      hitboxRafPending = false;
      syncHitbox();
    });
  }

  function setUiState(next) {
    if (uiState === next) return;
    uiState = next;
    invoke('set_expanded', { expanded: uiState === 'expanded' }).catch(() => {});
    render();
  }

  function showAlert(payload) {
    if (uiState === 'expanded' || isHidden) return;
    activeAlert = payload;
    if (alertTimer) clearTimeout(alertTimer);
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

  function renderCompact() {
    const musicActive = musicMod.isCompactActive();
    const timerActive = timerMod.isCompactActive();

    let modeClass = 'mode-idle';
    if (musicActive && timerActive) {
      modeClass = 'mode-dual';
      compactSlot.innerHTML = `
        <div class="compact-row">
          <div class="compact-group">${musicMod.renderCompact()}</div>
          <span class="compact-divider"></span>
          ${timerMod.renderCompact()}
        </div>
      `;
    } else if (musicActive) {
      modeClass = 'mode-music';
      compactSlot.innerHTML = `<div class="compact-row">${musicMod.renderCompact()}</div>`;
    } else if (timerActive) {
      modeClass = 'mode-timer';
      compactSlot.innerHTML = `<div class="compact-row is-centered">${timerMod.renderCompact()}</div>`;
    } else {
      compactSlot.innerHTML = '';
    }

    islandEl.classList.remove('mode-idle', 'mode-music', 'mode-timer', 'mode-dual');
    islandEl.classList.add(modeClass);
  }

  function isValidThumb(src) {
    return typeof src === 'string' && src.startsWith('data:image/jpeg;base64,');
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

  function render() {
    islandEl.classList.remove('state-compact', 'state-expanded', 'state-alert');
    islandEl.classList.add(`state-${uiState}`);
    islandEl.classList.toggle('is-playing', musicMod.isPlaying());
    islandEl.classList.toggle('is-hidden', isHidden);

    if (uiState === 'compact') {
      renderCompact();
    } else if (uiState === 'alert') {
      renderAlert();
    } else if (uiState === 'expanded') {
      renderExpanded();
    }

    scheduleHitboxSync();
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

  // Track hitbox throughout CSS spring animations
  islandEl.addEventListener('transitionend', scheduleHitboxSync);
  if (typeof ResizeObserver !== 'undefined') {
    new ResizeObserver(scheduleHitboxSync).observe(islandEl);
  }

  // Initialize modules
  const onChange = () => render();
  sysMod.init({ onChange, onAlert: showAlert });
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
          }, 150);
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
          }, 400);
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
      } else {
        timerMod.syncWallClock();
      }
      render();
    });

    await listen('media://update', ({ payload }) => {
      musicMod.setMedia(payload);
    });

    await listen('power://update', ({ payload }) => {
      sysMod.setPower(payload);
    });

    await listen('config://update', ({ payload }) => {
      if (payload && payload.expandMode) {
        expandMode = payload.expandMode;
        clearHoverTimers();
      }
      if (payload && payload.timerPresets) {
        timerMod.setPresets(payload.timerPresets);
      }
      render();
    });

    try {
      const init = await invoke('get_initial_state');
      if (init?.config) {
        expandMode = init.config.expandMode || 'hover';
        timerMod.setPresets(init.config.timerPresets);
      }
      if (init?.power) {
        sysMod.setPower(init.power);
      }
      if (init?.media) {
        musicMod.setMedia(init.media, { silent: true });
      }
    } catch (_) {
      // Fallback to defaults if initial invoke fails
    }

    render();
  }

  bootstrap();
})();
