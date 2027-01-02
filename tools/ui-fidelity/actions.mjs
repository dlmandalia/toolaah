// Per-side actions (CR-220). side is 'prototype' or 'app'. The config-level `<side>Actions` list runs
// first, on that side only. A state's `<side>Actions`, if present, replaces its `actions` for that side;
// otherwise `actions` runs on both sides.
export function actionsFor(cfg, state, side) {
  const key = side + 'Actions';
  const own = Array.isArray(state[key]) ? state[key] : (state.actions || []);
  return [...(cfg[key] || []), ...own];
}
