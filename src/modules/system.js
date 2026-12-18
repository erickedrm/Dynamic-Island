(() => {
  let clockTimer = null;
  let onChangeCallback = null;
  let isVisible = true;

  function formatTime() {
    const now = new Date();
    return now.toLocaleTimeString('es-MX', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
  }

  function scheduleClockTick() {
    if (clockTimer) {
      clearTimeout(clockTimer);
      clockTimer = null;
    }
    if (!isVisible) return;

    const now = new Date();
    const msToNextMin = (60 - now.getSeconds()) * 1000 - now.getMilliseconds() + 25;
    clockTimer = setTimeout(() => {
      if (onChangeCallback) onChangeCallback();
      scheduleClockTick();
    }, msToNextMin);
  }

  function setVisible(visible) {
    isVisible = visible;
    if (visible) {
      scheduleClockTick();
    } else if (clockTimer) {
      clearTimeout(clockTimer);
      clockTimer = null;
    }
  }

  function renderHeaderLeft() {
    return `<span class="exp-clock">${formatTime()}</span>`;
  }

  function init({ onChange }) {
    onChangeCallback = onChange;
    scheduleClockTick();
  }

  window.IslandRegistry.register({
    id: 'system',
    priority: 5,
    isCompactActive: () => false,
    init,
    setVisible,
    renderHeaderLeft,
  });
})();
