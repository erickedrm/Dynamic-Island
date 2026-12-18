(() => {
  let presets = [5, 15, 25];
  let status = 'idle'; // idle | running | paused
  let mode = 'timer'; // timer | pomodoro
  let phase = 'work'; // work | break
  let totalMs = 0;
  let remainingMs = 0;
  let endsAt = 0;
  let tickInterval = null;
  let onChangeCallback = null;
  let onTickCallback = null;
  let onAlertCallback = null;

  function formatMmSs(ms) {
    const totalSec = Math.max(0, Math.ceil(ms / 1000));
    const m = Math.floor(totalSec / 60);
    const s = totalSec % 60;
    return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }

  function stopTicker() {
    if (tickInterval) {
      clearInterval(tickInterval);
      tickInterval = null;
    }
  }

  function playDing() {
    const audio = document.getElementById('ding-audio');
    if (audio) {
      audio.currentTime = 0;
      audio.play().catch(() => {});
    }
  }

  function handleCompletion() {
    stopTicker();
    playDing();

    if (mode === 'pomodoro' && phase === 'work') {
      phase = 'break';
      totalMs = 5 * 60 * 1000;
      remainingMs = totalMs;
      endsAt = Date.now() + remainingMs;
      status = 'running';
      startTicker();
      if (onAlertCallback) {
        onAlertCallback({
          iconText: '🍅',
          title: 'Pomodoro completado',
          subtitle: 'Iniciando descanso de 5 min',
          duration: 3000,
        });
      }
    } else {
      const wasPomodoro = mode === 'pomodoro';
      status = 'idle';
      remainingMs = 0;
      totalMs = 0;
      if (onAlertCallback) {
        onAlertCallback({
          iconText: '⏰',
          title: wasPomodoro ? 'Descanso terminado' : 'Temporizador terminado',
          subtitle: 'Tiempo cumplido',
          duration: 3000,
        });
      }
    }

    if (onChangeCallback) onChangeCallback();
  }

  function startTicker() {
    stopTicker();
    tickInterval = setInterval(() => {
      if (status !== 'running') return;
      remainingMs = Math.max(0, endsAt - Date.now());
      if (remainingMs <= 0) {
        handleCompletion();
      } else if (onTickCallback) {
        onTickCallback();
      } else if (onChangeCallback) {
        onChangeCallback();
      }
    }, 1000);
  }

  function updateTickDom(root) {
    if (status !== 'running') return;
    const curMs = Math.max(0, endsAt - Date.now());
    const text = formatMmSs(curMs);
    const digitsEl = root.querySelector('.timer-digits');
    if (digitsEl) digitsEl.textContent = text;
    const bigEl = root.querySelector('.timer-big');
    if (bigEl) bigEl.textContent = text;
    const ringEl = root.querySelector('.timer-ring-fg');
    if (ringEl && totalMs > 0) {
      const ratio = Math.max(0, Math.min(1, curMs / totalMs));
      const circ = 2 * Math.PI * 6.5;
      ringEl.setAttribute('stroke-dashoffset', (circ * (1 - ratio)).toFixed(2));
    }
  }

  function startMinutes(minutes, isPomodoro = false) {
    mode = isPomodoro ? 'pomodoro' : 'timer';
    phase = 'work';
    totalMs = minutes * 60 * 1000;
    remainingMs = totalMs;
    endsAt = Date.now() + remainingMs;
    status = 'running';
    startTicker();
    if (onChangeCallback) onChangeCallback();
  }

  function togglePause() {
    if (status === 'running') {
      remainingMs = Math.max(0, endsAt - Date.now());
      status = 'paused';
      stopTicker();
    } else if (status === 'paused') {
      endsAt = Date.now() + remainingMs;
      status = 'running';
      startTicker();
    }
    if (onChangeCallback) onChangeCallback();
  }

  function reset() {
    stopTicker();
    status = 'idle';
    remainingMs = 0;
    totalMs = 0;
    if (onChangeCallback) onChangeCallback();
  }

  function syncWallClock() {
    if (status === 'running') {
      remainingMs = Math.max(0, endsAt - Date.now());
      if (remainingMs <= 0) {
        handleCompletion();
      } else if (onChangeCallback) {
        onChangeCallback();
      }
    }
  }

  function setPresets(nextPresets) {
    if (Array.isArray(nextPresets) && nextPresets.length > 0) {
      presets = nextPresets;
    }
  }

  function renderCompact() {
    const curMs = status === 'running' ? Math.max(0, endsAt - Date.now()) : remainingMs;
    const ratio = totalMs > 0 ? Math.max(0, Math.min(1, curMs / totalMs)) : 0;
    const r = 6.5;
    const circ = 2 * Math.PI * r;
    const offset = circ * (1 - ratio);

    return `
      <div class="timer-compact">
        <svg class="timer-ring" viewBox="0 0 18 18" aria-hidden="true">
          <circle class="timer-ring-bg" cx="9" cy="9" r="${r}" />
          <circle
            class="timer-ring-fg"
            cx="9"
            cy="9"
            r="${r}"
            stroke-dasharray="${circ.toFixed(2)}"
            stroke-dashoffset="${offset.toFixed(2)}"
          />
        </svg>
        <span class="timer-digits">${formatMmSs(curMs)}</span>
      </div>
    `;
  }

  function renderExpanded() {
    if (status === 'idle') {
      const presetBtns = presets
        .map((m) => `<button class="chip-btn" data-timer-min="${m}">${m}m</button>`)
        .join('');
      return `
        <div class="timer-bar">
          <div class="timer-presets">
            <span class="timer-label">Timer</span>
            ${presetBtns}
            <button class="chip-btn pomodoro" data-timer-pomodoro="1">🍅 25+5</button>
          </div>
        </div>
      `;
    }

    const curMs = status === 'running' ? Math.max(0, endsAt - Date.now()) : remainingMs;
    const phaseText =
      mode === 'pomodoro' ? (phase === 'work' ? 'Enfoque' : 'Descanso') : 'Timer';

    return `
      <div class="timer-bar">
        <div class="timer-active-left">
          <span class="timer-big">${formatMmSs(curMs)}</span>
          <span class="timer-phase">${phaseText}</span>
        </div>
        <div class="timer-actions">
          <button class="chip-btn" data-timer-toggle="1">${
            status === 'running' ? 'Pausar' : 'Reanudar'
          }</button>
          <button class="chip-btn" data-timer-reset="1">Reiniciar</button>
        </div>
      </div>
    `;
  }

  function bindEvents(root) {
    root.querySelectorAll('[data-timer-min]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const mins = Number(btn.getAttribute('data-timer-min'));
        if (mins > 0) startMinutes(mins, false);
      });
    });

    const pomo = root.querySelector('[data-timer-pomodoro]');
    if (pomo) {
      pomo.addEventListener('click', (e) => {
        e.stopPropagation();
        startMinutes(25, true);
      });
    }

    const toggleBtn = root.querySelector('[data-timer-toggle]');
    if (toggleBtn) {
      toggleBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        togglePause();
      });
    }

    const resetBtn = root.querySelector('[data-timer-reset]');
    if (resetBtn) {
      resetBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        reset();
      });
    }
  }

  function init({ onChange, onTick, onAlert }) {
    onChangeCallback = onChange;
    onTickCallback = onTick;
    onAlertCallback = onAlert;
  }

  window.IslandRegistry.register({
    id: 'timer',
    priority: 20,
    isCompactActive: () => status !== 'idle',
    setPresets,
    syncWallClock,
    updateTickDom,
    renderCompact,
    renderExpanded,
    bindEvents,
    init,
  });
})();
