(() => {
  const MAX_ITEMS = 5;
  const MAX_IMAGE_BYTES = 15 * 1024 * 1024;
  const NATIVE_MIMES = new Set(['image/png', 'image/jpeg', 'image/bmp']);
  const IMAGE_EXT_RE = /\.(png|jpe?g|webp|gif|bmp|avif|svg)$/i;
  const NATIVE_EXT_RE = /\.(png|jpe?g|bmp)$/i;

  let items = [];
  let dragActive = false;
  let copiedId = null;
  let copiedTimer = null;
  let statusText = '';
  let statusKind = ''; // '' | 'loading' | 'error'
  let statusTimer = null;
  let onChangeCallback = null;

  function esc(str) {
    return String(str || '')
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;');
  }

  function isValidThumb(src) {
    return typeof src === 'string' && src.startsWith('data:image/jpeg;base64,');
  }

  function formatSize(bytes) {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function sourceLabel(source) {
    if (source === 'recorte') return 'Recorte';
    if (source === 'web') return 'Web';
    return 'Imagen';
  }

  function setStatus(text, kind = '', autoClearMs = 3000) {
    statusText = text;
    statusKind = kind;
    if (statusTimer) {
      clearTimeout(statusTimer);
      statusTimer = null;
    }
    if (onChangeCallback) onChangeCallback();
    if (text && autoClearMs > 0) {
      statusTimer = setTimeout(() => {
        statusText = '';
        statusKind = '';
        statusTimer = null;
        if (onChangeCallback) onChangeCallback();
      }, autoClearMs);
    }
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

  function arrayBufferToBase64(buffer) {
    const bytes = new Uint8Array(buffer);
    const chunkSize = 0x8000;
    let binary = '';
    for (let i = 0; i < bytes.length; i += chunkSize) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunkSize));
    }
    return btoa(binary);
  }

  function base64ToBlob(b64, mime) {
    const binary = atob(b64);
    const len = binary.length;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i += 1) {
      bytes[i] = binary.charCodeAt(i);
    }
    return new Blob([bytes], { type: mime || 'image/png' });
  }

  async function blobToPngBase64(blob) {
    const bitmap = await createImageBitmap(blob);
    try {
      const canvas = document.createElement('canvas');
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const ctx = canvas.getContext('2d');
      ctx.drawImage(bitmap, 0, 0);
      const dataUrl = canvas.toDataURL('image/png');
      const comma = dataUrl.indexOf(',');
      return comma >= 0 ? dataUrl.slice(comma + 1) : '';
    } finally {
      bitmap.close();
    }
  }

  function extractImageFromDataTransfer(dt) {
    const html = dt.getData('text/html');
    if (html) {
      try {
        const doc = new DOMParser().parseFromString(html, 'text/html');
        const img = doc.querySelector('img');
        if (img) {
          let src = img.getAttribute('src') || '';
          if (!src) {
            const srcset = img.getAttribute('srcset') || '';
            src = srcset.split(',')[0]?.trim().split(/\s+/)[0] || '';
          }
          if (src) {
            return { url: src.trim(), name: (img.getAttribute('alt') || '').trim() };
          }
        }
      } catch (_) {
        // Fallback to text/uri-list
      }
    }

    const uriList = dt.getData('text/uri-list');
    if (uriList) {
      const firstUrl = uriList
        .split(/\r?\n/)
        .map((line) => line.trim())
        .find((line) => line && !line.startsWith('#'));
      if (firstUrl) {
        return { url: firstUrl, name: '' };
      }
    }
    return null;
  }

  function isImageFile(file) {
    if (!file) return false;
    if (file.type && file.type.startsWith('image/')) return true;
    return IMAGE_EXT_RE.test(file.name || '');
  }

  async function handleFileDrop(files, invoke) {
    const imageFiles = Array.from(files).filter(isImageFile);
    if (imageFiles.length === 0) {
      setStatus('Solo se admiten imágenes y recortes', 'error', 3000);
      return;
    }

    setStatus('Guardando imagen…', 'loading', 0);
    let saved = 0;
    let failed = 0;

    for (const file of imageFiles.slice(0, MAX_ITEMS)) {
      if (file.size > MAX_IMAGE_BYTES) {
        failed += 1;
        continue;
      }
      try {
        let b64 = '';
        const mime = (file.type || '').toLowerCase();
        const isNative = NATIVE_MIMES.has(mime) || (!mime && NATIVE_EXT_RE.test(file.name || ''));
        if (isNative) {
          b64 = arrayBufferToBase64(await file.arrayBuffer());
        } else {
          b64 = await blobToPngBase64(file);
        }
        if (!b64) {
          failed += 1;
          continue;
        }
        await invoke('shelf_add_image_bytes', {
          dataBase64: b64,
          name: file.name || null,
          source: 'imagen',
        });
        saved += 1;
      } catch (_) {
        failed += 1;
      }
    }

    if (saved > 0 && failed === 0) {
      setStatus('', '');
    } else if (saved > 0) {
      setStatus('Algunas imágenes no se pudieron guardar', 'error', 3000);
    } else {
      setStatus('No se pudo leer la imagen', 'error', 3000);
    }
  }

  async function handleDataUrlDrop(dataUrl, name, invoke) {
    const match = /^data:(image\/[a-z0-9.+-]+)(?:;[^,]*)?;base64,(.+)$/i.exec(dataUrl);
    if (!match) {
      setStatus('Solo se admiten imágenes y recortes', 'error', 3000);
      return;
    }
    const mime = match[1].toLowerCase();
    const rawB64 = match[2].trim();

    setStatus('Guardando imagen…', 'loading', 0);
    try {
      const b64 = NATIVE_MIMES.has(mime)
        ? rawB64
        : await blobToPngBase64(base64ToBlob(rawB64, mime));
      await invoke('shelf_add_image_bytes', {
        dataBase64: b64,
        name: name || null,
        source: 'web',
      });
      setStatus('', '');
    } catch (_) {
      setStatus('No se pudo guardar la imagen', 'error', 3000);
    }
  }

  async function handleUrlDrop(url, name, invoke) {
    setStatus('Guardando imagen…', 'loading', 0);
    try {
      const res = await invoke('shelf_add_image_url', {
        url,
        name: name || null,
      });
      if (res && res.status === 'needsDecode' && res.dataBase64) {
        const blob = base64ToBlob(res.dataBase64, res.mime || 'image/webp');
        const pngB64 = await blobToPngBase64(blob);
        await invoke('shelf_add_image_bytes', {
          dataBase64: pngB64,
          name: res.name || name || null,
          source: 'web',
        });
      }
      setStatus('', '');
    } catch (_) {
      setStatus('No se pudo bajar — usa Copiar imagen', 'error', 3200);
    }
  }

  function handleDrop(dt, invoke) {
    if (!dt) return;
    if (dt.files && dt.files.length > 0) {
      handleFileDrop(dt.files, invoke);
      return;
    }
    const found = extractImageFromDataTransfer(dt);
    if (!found || !found.url) {
      setStatus('Solo se admiten imágenes y recortes', 'error', 3000);
      return;
    }
    if (found.url.startsWith('data:image/')) {
      handleDataUrlDrop(found.url, found.name, invoke);
      return;
    }
    if (found.url.startsWith('http://') || found.url.startsWith('https://')) {
      handleUrlDrop(found.url, found.name, invoke);
      return;
    }
    setStatus('Solo se admiten imágenes y recortes', 'error', 3000);
  }

  function renderStatusBanner() {
    if (!statusText) return '';
    const cls = statusKind === 'error' ? 'shelf-status is-error' : 'shelf-status';
    return `<div class="${cls}">${esc(statusText)}</div>`;
  }

  function renderExpanded() {
    if (items.length === 0) {
      return `
        <div class="drop-zone ${dragActive ? 'is-drag-over' : ''}">
          <div class="drop-icon">🖼️</div>
          <div class="drop-title">${
            dragActive ? 'Suelta la imagen aquí' : 'Arrastra imágenes o haz recortes'
          }</div>
          <div class="drop-sub">Win+Shift+S, copiar imagen o arrastrar de internet (máx. ${MAX_ITEMS})</div>
          ${renderStatusBanner()}
        </div>
      `;
    }

    const rows = items
      .map((item) => {
        const isCopied = copiedId === item.id;
        const thumbHtml = isValidThumb(item.thumb)
          ? `<img class="shelf-thumb" src="${item.thumb}" alt="" draggable="false" />`
          : `<div class="shelf-thumb"></div>`;
        return `
          <div class="shelf-item" data-shelf-id="${item.id}" draggable="false" title="Arrastra hacia otra app o copia">
            ${thumbHtml}
            <div class="shelf-meta">
              <div class="shelf-name-row">
                <span class="shelf-name">${esc(item.name)}</span>
                <span class="shelf-source-tag">${sourceLabel(item.source)}</span>
              </div>
              <div class="shelf-size">${item.width}×${item.height} · ${formatSize(item.sizeBytes)} · ${esc(item.time)}</div>
            </div>
            <div class="shelf-actions">
              <button class="mini-action ${isCopied ? 'is-ok' : ''}" data-shelf-copy="${item.id}" title="Copiar imagen (Ctrl+V)">${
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
          <span class="panel-hint">Arrastra a otra app o copia con 📋 (${items.length}/${MAX_ITEMS})</span>
          <button class="link-btn" id="btn-shelf-clear">Limpiar</button>
        </div>
        ${renderStatusBanner()}
        <div class="shelf-list">${rows}</div>
      </div>
    `;
  }

  function bindEvents(root, invoke) {
    root.querySelectorAll('.shelf-item').forEach((row) => {
      row.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.target.closest('.mini-action')) return;
        e.preventDefault();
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
        invoke('shelf_copy_image', { id })
          .then(() => {
            copiedId = id;
            if (copiedTimer) clearTimeout(copiedTimer);
            if (onChangeCallback) onChangeCallback();
            copiedTimer = setTimeout(() => {
              copiedId = null;
              if (onChangeCallback) onChangeCallback();
            }, 1200);
          })
          .catch(() => {
            setStatus('No se pudo copiar la imagen', 'error', 2600);
          });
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
    isDragActive: () => dragActive,
    handleDrop,
    getCount: () => items.length,
    renderExpanded,
    bindEvents,
  });
})();
