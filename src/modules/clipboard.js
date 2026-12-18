(() => {
  let items = [];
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

  function setItems(next) {
    items = Array.isArray(next) ? next : [];
    if (onChangeCallback) onChangeCallback();
  }

  function renderExpanded() {
    if (items.length === 0) {
      return `
        <div class="drop-zone">
          <div class="drop-icon">📋</div>
          <div class="drop-title">Historial vacío</div>
          <div class="drop-sub">Los últimos 6 textos que copies en Windows aparecerán aquí</div>
        </div>
      `;
    }

    const rows = items
      .map((item) => {
        const isCopied = copiedId === item.id;
        return `
          <button class="clip-item ${isCopied ? 'is-ok' : ''}" data-clip-id="${item.id}" title="${esc(item.text)}">
            <span class="clip-preview">${esc(item.preview)}</span>
            <span class="clip-time">${isCopied ? 'Copiado ✓' : esc(item.time)}</span>
          </button>
        `;
      })
      .join('');

    return `
      <div class="panel-wrap">
        <div class="panel-top">
          <span class="panel-hint">Un clic para copiar de nuevo (${items.length}/6)</span>
          <button class="link-btn" id="btn-clip-clear">Limpiar</button>
        </div>
        <div class="clip-list">${rows}</div>
      </div>
    `;
  }

  function bindEvents(root, invoke) {
    root.querySelectorAll('[data-clip-id]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const id = Number(btn.getAttribute('data-clip-id'));
        if (!id) return;
        invoke('copy_clip_item', { id })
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

    const clearBtn = root.querySelector('#btn-clip-clear');
    if (clearBtn) {
      clearBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        invoke('clear_clip_history').catch(() => {});
      });
    }
  }

  function init({ onChange }) {
    onChangeCallback = onChange;
  }

  window.IslandRegistry.register({
    id: 'clipboard',
    priority: 12,
    isCompactActive: () => false,
    init,
    setItems,
    getCount: () => items.length,
    renderExpanded,
    bindEvents,
  });
})();
