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
  const shelfMod = window.IslandRegistry.getById('shelf');
  const clipMod = window.IslandRegistry.getById('clipboard');

  const TARGET_HITBOX = {
    'mode-idle': { left: 152, top: 8, right: 268, bottom: 38 },
    'mode-status': { left: 132, top: 8, right: 288, bottom: 40 },
    'mode-music': { left: 112, top: 8, right: 308, bottom: 40 },
    'mode-timer': { left: 133, top: 8, right: 287, bottom: 40 },
    'mode-dual': { left: 88, top: 8, right: 332, bottom: 40 },
    alert: { left: 62, top: 8, right: 358, bottom: 54 },
    expanded: { left: 16, top: 8, right: 404, bottom: 244 },
  };

  const PEEK_HITBOX = {
    'mode-idle': { left: 164, top: 0, right: 256, bottom: 12 },
    'mode-status': { left: 144, top: 0, right: 276, bottom: 20 },
    'mode-music': { left: 117, top: 0, right: 303, bottom: 20 },
    'mode-timer': { left: 148, top: 0, right: 272, bottom: 20 },
    'mode-dual': { left: 97, top: 0, right: 323, bottom: 20 },
    alert: { left: 62, top: 6, right: 358, bottom: 52 },
    expanded: { left: 16, top: 6, right: 404, bottom: 242 },
  };

  let expandMode = 'hover'; // 'hover' | 'click'
  let peekMode = true;
  let isGhost = false;
  let isDraggingOut = false;
  let uiState = 'compact'; // 'compact' | 'expanded' | 'alert'
  let activeTab = 'home'; // 'home' | 'shelf' | 'clipboard'
  let compactModeClass = 'mode-idle';
  let isHidden = false;
  let hoverOpenTimer = null;
  let hoverCloseTimer = null;
  let alertTimer = null;
  let activeAlert = null;
  let lastHitbox = null;
  let dragDepth = 0;
  let dragSafetyTimer = null;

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
    const boxes = peekMode ? PEEK_HITBOX : TARGET_HITBOX;
    if (uiState === 'expanded') {
      sendHitbox(boxes.expanded);
    } else if (uiState === 'alert') {
      sendHitbox(boxes.alert);
    } else {
      sendHitbox(boxes[compactModeClass] || boxes['mode-idle']);
    }
  }

  function setUiState(next) {
    if (uiState === next) return;
    if (next !== 'expanded') {
      musicMod.cancelScrub();
    }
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
    const shelfCount = shelfMod.getCount();
    const hasStatus = sysMod.hasCompactIndicators(shelfCount);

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
    } else if (hasStatus) {
      compactModeClass = 'mode-status';
      compactSlot.innerHTML = `<div class="compact-row is-centered"><div class="status-cluster">${sysMod.renderCompactIndicators(shelfCount)}</div></div>`;
    } else {
      compactModeClass = 'mode-idle';
      compactSlot.innerHTML = `<span class="idle-dot" aria-hidden="true"></span><span class="peek-bar" aria-hidden="true"></span>`;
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
    const shelfCount = shelfMod.getCount();
    const clipCount = clipMod.getCount();

    let bodyHtml = '';
    if (activeTab === 'home') {
      bodyHtml = `
        <div class="tab-body">
          ${sysMod.renderPrivacyBanner()}
          ${musicMod.renderExpanded()}
          ${timerMod.renderExpanded()}
        </div>
      `;
    } else if (activeTab === 'shelf') {
      bodyHtml = `<div class="tab-body">${shelfMod.renderExpanded()}</div>`;
    } else {
      bodyHtml = `<div class="tab-body">${clipMod.renderExpanded()}</div>`;
    }

    expandedSlot.innerHTML = `
      <div class="expanded-wrap">
        <div class="exp-header">
          <div class="tab-strip" role="tablist">
            <button class="tab-btn ${activeTab === 'home' ? 'is-active' : ''}" data-tab="home">Inicio</button>
            <button class="tab-btn ${activeTab === 'shelf' ? 'is-active' : ''}" data-tab="shelf">
              Imágenes${shelfCount > 0 ? ` <span class="tab-badge">${shelfCount}</span>` : ''}
            </button>
            <button class="tab-btn ${activeTab === 'clipboard' ? 'is-active' : ''}" data-tab="clipboard">
              Notas${clipCount > 0 ? ` <span class="tab-badge">${clipCount}</span>` : ''}
            </button>
          </div>
          <div class="exp-header-right">
            ${sysMod.renderHeaderActions()}
            <button class="btn-close" id="btn-collapse" title="Cerrar">✕</button>
          </div>
        </div>
        ${bodyHtml}
      </div>
    `;

    expandedSlot.querySelectorAll('[data-tab]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const nextTab = btn.getAttribute('data-tab');
        if (nextTab && nextTab !== activeTab) {
          if (nextTab !== 'home') {
            musicMod.cancelScrub();
          }
          activeTab = nextTab;
          renderExpanded();
          musicMod.syncProgressTicker(
            uiState === 'expanded' && activeTab === 'home' && !isHidden,
            islandEl
          );
        }
      });
    });

    sysMod.bindHeaderEvents(expandedSlot, invoke);
    if (activeTab === 'home') {
      musicMod.bindEvents(expandedSlot);
      timerMod.bindEvents(expandedSlot);
    } else if (activeTab === 'shelf') {
      shelfMod.bindEvents(expandedSlot, invoke);
    } else if (activeTab === 'clipboard') {
      clipMod.bindEvents(expandedSlot, invoke);
    }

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
      'mode-status',
      'mode-music',
      'mode-timer',
      'mode-dual'
    );
    document.body.classList.toggle('peek-mode', peekMode);
    islandEl.classList.add(`state-${uiState}`, compactModeClass);
    islandEl.classList.toggle('is-peek', peekMode);
    islandEl.classList.toggle('is-ghost', isGhost);
    islandEl.classList.toggle('is-dragging-out', isDraggingOut);
    islandEl.classList.toggle('is-playing', musicMod.isPlaying());
    islandEl.classList.toggle('has-timer', timerMod.isCompactActive());
    islandEl.classList.toggle('is-awake', sysMod.isAwake());
    islandEl.classList.toggle('is-hidden', isHidden);
    musicMod.syncProgressTicker(
      uiState === 'expanded' && activeTab === 'home' && !isHidden,
      islandEl
    );
  }

  function renderData() {
    renderCompact();
    renderExpanded();
    updateClasses();
    sendTargetHitbox();
  }

  function isPotentialImageDrag(dt) {
    if (!dt) return false;
    const types = Array.from(dt.types || []);
    if (types.includes('text/uri-list') || types.includes('text/html')) {
      return true;
    }
    const items = Array.from(dt.items || []);
    if (items.length > 0) {
      return items.some((it) => it.kind === 'file' && (!it.type || it.type.startsWith('image/')));
    }
    return types.includes('Files');
  }

  function endDragIn() {
    dragDepth = 0;
    if (dragSafetyTimer) {
      clearTimeout(dragSafetyTimer);
      dragSafetyTimer = null;
    }
    if (shelfMod.isDragActive()) {
      shelfMod.setDragActive(false);
    }
    invoke('set_drag_in', { active: false }).catch(() => {});
  }

  function refreshDragSafetyTimer() {
    if (dragSafetyTimer) clearTimeout(dragSafetyTimer);
    dragSafetyTimer = setTimeout(() => {
      endDragIn();
    }, 450);
  }

  // Block browser context menu and handle HTML5 image drag-and-drop (clipboard + web + image files)
  document.addEventListener('contextmenu', (e) => e.preventDefault());

  document.addEventListener('dragenter', (e) => {
    if (isHidden || !isPotentialImageDrag(e.dataTransfer)) return;
    e.preventDefault();
    dragDepth += 1;
    clearHoverTimers();
    if (alertTimer) {
      clearTimeout(alertTimer);
      alertTimer = null;
    }
    if (!shelfMod.isDragActive()) {
      activeTab = 'shelf';
      shelfMod.setDragActive(true);
      invoke('set_drag_in', { active: true }).catch(() => {});
      renderExpanded();
      setUiState('expanded');
    }
    refreshDragSafetyTimer();
  });

  document.addEventListener('dragover', (e) => {
    e.preventDefault();
    if (e.dataTransfer) {
      e.dataTransfer.dropEffect = isPotentialImageDrag(e.dataTransfer) ? 'copy' : 'none';
    }
    if (shelfMod.isDragActive()) {
      refreshDragSafetyTimer();
    }
  });

  document.addEventListener('dragleave', () => {
    if (!shelfMod.isDragActive()) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) {
      endDragIn();
    }
  });

  document.addEventListener('drop', (e) => {
    e.preventDefault();
    e.stopPropagation();
    const dt = e.dataTransfer;
    endDragIn();
    if (isHidden || !dt) return;
    activeTab = 'shelf';
    renderExpanded();
    setUiState('expanded');
    shelfMod.handleDrop(dt, invoke);
  });

  // Right-click on the capsule triggers 4s Ghost click-through mode
  islandEl.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    e.stopPropagation();
    clearHoverTimers();
    if (alertTimer) {
      clearTimeout(alertTimer);
      alertTimer = null;
    }
    if (uiState !== 'compact') {
      setUiState('compact');
    }
    invoke('trigger_ghost', { durationMs: 4000 }).catch(() => {});
  });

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

  islandEl.addEventListener('transitionend', (e) => {
    if (e.target === islandEl && (e.propertyName === 'width' || e.propertyName === 'height')) {
      syncHitboxFromDom();
    }
  });

  const onChange = () => renderData();
  sysMod.init({ onChange, onAlert: showAlert });
  musicMod.init({
    onChange,
    onAlert: showAlert,
    onCommand: (cmd) => invoke('media_command', { cmd }).catch(() => {}),
    onSeek: (positionMs) => invoke('media_seek', { positionMs }).catch(() => {}),
  });
  timerMod.init({
    onChange,
    onTick: () => timerMod.updateTickDom(islandEl),
    onAlert: showAlert,
  });
  shelfMod.init({ onChange });
  clipMod.init({ onChange });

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
        if (
          uiState === 'expanded' &&
          !hoverCloseTimer &&
          !shelfMod.isDragActive() &&
          !isDraggingOut &&
          !musicMod.isScrubbing()
        ) {
          hoverCloseTimer = setTimeout(() => {
            hoverCloseTimer = null;
            if (!shelfMod.isDragActive() && !isDraggingOut && !musicMod.isScrubbing()) {
              setUiState('compact');
            }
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

    await listen('island://drag-out', ({ payload: active }) => {
      isDraggingOut = Boolean(active);
      updateClasses();
    });

    await listen('shelf://captured', ({ payload }) => {
      if (isHidden || uiState === 'expanded' || !payload?.thumb) return;
      showAlert({
        thumb: payload.thumb,
        title: payload.title || 'Recorte guardado',
        subtitle: payload.subtitle || 'Listo para arrastrar',
        duration: 1900,
      });
    });

    await listen('island://ghost', ({ payload: ghost }) => {
      isGhost = Boolean(ghost);
      if (isGhost) {
        musicMod.cancelScrub();
        endDragIn();
        clearHoverTimers();
        if (alertTimer) {
          clearTimeout(alertTimer);
          alertTimer = null;
        }
        if (uiState !== 'compact') {
          uiState = 'compact';
          invoke('set_expanded', { expanded: false }).catch(() => {});
        }
      }
      updateClasses();
      sendTargetHitbox();
    });

    await listen('island://visibility', ({ payload: visible }) => {
      isHidden = !visible;
      sysMod.setVisible(visible);
      if (!visible) {
        musicMod.cancelScrub();
        endDragIn();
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

    await listen('media://update', ({ payload }) => musicMod.setMedia(payload));
    await listen('awake://update', ({ payload }) => sysMod.setAwake(payload));
    await listen('privacy://update', ({ payload }) => sysMod.setPrivacy(payload));
    await listen('shelf://update', ({ payload }) => shelfMod.setItems(payload));
    await listen('clipboard://update', ({ payload }) => clipMod.setItems(payload));

    await listen('update://installing', ({ payload: ver }) => {
      showAlert({
        iconText: '⬇️',
        title: `Actualizando a ${ver || 'nueva versión'}`,
        subtitle: 'Se reiniciará automáticamente…',
        duration: 5000,
      });
    });

    await listen('update://error', ({ payload: msg }) => {
      showAlert({
        iconText: '⚠️',
        title: 'Error de actualización',
        subtitle: typeof msg === 'string' && msg ? msg : 'Intenta más tarde',
        duration: 3200,
      });
    });

    await listen('update://uptodate', ({ payload: ver }) => {
      showAlert({
        iconText: '✓',
        title: 'Dynamic Island al día',
        subtitle: ver ? `Versión actual v${ver}` : 'Tienes la última versión',
        duration: 2400,
      });
    });

    await listen('config://update', ({ payload }) => {
      if (payload && payload.expandMode) {
        expandMode = payload.expandMode;
        clearHoverTimers();
      }
      if (payload && typeof payload.peekMode === 'boolean') {
        peekMode = payload.peekMode;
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
        if (typeof init.config.peekMode === 'boolean') {
          peekMode = init.config.peekMode;
        }
        timerMod.setPresets(init.config.timerPresets);
      }
      if (init?.media) musicMod.setMedia(init.media, { silent: true });
      if (typeof init?.awake === 'boolean') sysMod.setAwake(init.awake);
      if (init?.privacy) sysMod.setPrivacy(init.privacy);
      if (init?.shelf) shelfMod.setItems(init.shelf);
      if (init?.clipboard) clipMod.setItems(init.clipboard);
    } catch (_) {
      // Fallback to defaults if initial invoke fails
    }

    renderData();
    requestAnimationFrame(syncHitboxFromDom);
  }

  bootstrap();
})();
