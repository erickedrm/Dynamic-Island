(() => {
  let items = [];
  let dragActive = false;
  let copiedId = null;
  let copiedTimer = null;
  let onChangeCallback = null;

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;');
  }

  function formatSize(bytes, isDir) {
    if (isDir) return 'Carpeta';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function setItems(next) {
    items = Array.isArray(next) ? next : [];
    if (onChangeCallback) onChangeCallback();
  }

  function setDragActive(active) {
    const val = Boolean(active);
    if (dragActive === val) return;
    dragActive = val;
    if (onChangeCallback) onChangeCallback();
  }

  function renderExpanded() {
    if (items.length === 0) {
      return `
        <div class="drop-zone ${dragActive ? 'is-drag-over' : ''}">
          <div class="drop-icon">📎</div>
          <div class="drop-title">${
            dragActive ? 'Suelta para guardar aquí' : 'Arrastra archivos o carpetas aquí'
          }</div>
          <div class="drop-sub">Guárdalos un momento para arrastrarlos o copiarlos a otra app</div>
        </div>
      `;
    }

    const rows = items
      .map((item) => {
        const badge = esc((item.ext || 'file').slice(0, 4).toUpperCase());
        const isCopied = copiedId === item.id;
        return `
          <div class="shelf-item" data-shelf-id="${item.id}" draggable="false" title="Arrastra hacia otra app o copia">
            <span class="ext-badge">${badge}</span>
            <div class="shelf-meta">
              <div class="shelf-name">${esc(item.name)}</div>
              <div class="shelf-size">${formatSize(item.sizeBytes, item.isDir)}</div>
            </div>
            <div class="shelf-actions">
              <button class="mini-action ${isCopied ? 'is-ok' : ''}" data-shelf-copy="${item.id}" title="Copiar archivo (Ctrl+V)">${
                isCopied ? '✓' : '📋'
              }</button>
              <button class="mini-action" data-shelf-del="${item.id}" title="Quitar">✕</button>
            </div>
          </div>
        `;
      })
      .join('');

    return `
      <div class="panel-wrap ${dragActive ? 'is-drag-over' : ''}">
        <div class="panel-top">
          <span class="panel-hint">Arrastra hacia otra ventana o copia con 📋</span>
          <button class="link-btn" id="btn-shelf-clear">Limpiar</button>
        </div>
        <div class="shelf-list">${rows}</div>
      </div>
    `;
  }

  function bindEvents(root, invoke) {
    root.querySelectorAll('.shelf-item').forEach((row) => {
      row.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.target.closest('.mini-action')) return;
        const id = Number(row.getAttribute('data-shelf-id'));
        if (!id) return;

        const startX = e.clientX;
        const startY = e.clientY;
        let triggered = false;

        const onMove = (ev) => {
          if (triggered) return;
          const dx = ev.clientX - startX;
          const dy = ev.clientY - startY;
          if (Math.hypot(dx, dy) > 6) {
            triggered = true;
            cleanup();
            invoke('shelf_start_drag', { id }).catch(() => {});
          }
        };

        const cleanup = () => {
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', cleanup);
          window.removeEventListener('pointercancel', cleanup);
        };

        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', cleanup);
        window.addEventListener('pointercancel', cleanup);
      });
    });

    root.querySelectorAll('[data-shelf-copy]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const id = Number(btn.getAttribute('data-shelf-copy'));
        if (!id) return;
        invoke('shelf_copy_file', { id })
          .then(() => {
            copiedId = id;
            if (copiedTimer) clearTimeout(copiedTimer);
            if (onChangeCallback) onChangeCallback();
            copiedTimer = setTimeout(() => {
              copiedId = null;
              if (onChangeCallback) onChangeCallback();
            }, 1200);
          })
          .catch(() => {});
      });
    });

    root.querySelectorAll('[data-shelf-del]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const id = Number(btn.getAttribute('data-shelf-del'));
        if (id) invoke('shelf_remove', { id }).catch(() => {});
      });
    });

    const clearBtn = root.querySelector('#btn-shelf-clear');
    if (clearBtn) {
      clearBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        invoke('shelf_clear').catch(() => {});
      });
    }
  }

  function init({ onChange }) {
    onChangeCallback = onChange;
  }

  window.IslandRegistry.register({
    id: 'shelf',
    priority: 15,
    isCompactActive: () => false,
    init,
    setItems,
    setDragActive,
    getCount: () => items.length,
    renderExpanded,
    bindEvents,
  });
})();
