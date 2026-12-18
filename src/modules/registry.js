/**
 * Central module registry.
 * Modules register { id, priority, isCompactActive, renderCompact, renderExpanded }.
 * Future v2 modules (e.g. Casa-inteligente 3D widget) plug in here without altering core layout.
 */
window.IslandRegistry = (() => {
  const modules = new Map();

  function register(mod) {
    modules.set(mod.id, mod);
  }

  function getById(id) {
    return modules.get(id);
  }

  function getAll() {
    return Array.from(modules.values()).sort((a, b) => (b.priority || 0) - (a.priority || 0));
  }

  function getActiveCompact() {
    return getAll().filter((m) => typeof m.isCompactActive === 'function' && m.isCompactActive());
  }

  return { register, getById, getAll, getActiveCompact };
})();
