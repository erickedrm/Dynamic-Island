(() => {
  let power = { hasBattery: false, percent: 100, charging: true };
  let clockTimer = null;
  let onChangeCallback = null;
  let onAlertCallback = null;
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

  function setPower(next) {
    const prev = power;
    power = next || power;
    if (power.hasBattery && power.chargerChanged && prev.hasBattery) {
      if (onAlertCallback) {
        onAlertCallback({
          iconText: power.charging ? '⚡' : '🔋',
          title: power.charging ? 'Cargador conectado' : 'En batería',
          subtitle: `${power.percent}% disponible`,
          duration: 2400,
        });
      }
    }
    if (onChangeCallback) onChangeCallback();
  }

  function renderHeaderLeft() {
    const batteryHtml = power.hasBattery
      ? `<span class="battery-pill ${power.charging ? 'is-charging' : ''}">${
          power.charging ? '⚡' : '🔋'
        } ${power.percent}%</span>`
      : '';
    return `<span class="exp-clock">${formatTime()}</span>${batteryHtml}`;
  }

  function init({ onChange, onAlert }) {
    onChangeCallback = onChange;
    onAlertCallback = onAlert;
    scheduleClockTick();
  }

  window.IslandRegistry.register({
    id: 'system',
    priority: 5,
    isCompactActive: () => false,
    init,
    setPower,
    setVisible,
    renderHeaderLeft,
  });
})();
