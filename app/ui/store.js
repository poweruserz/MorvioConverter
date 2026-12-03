// The presets and app settings being edited, shared by the Presets and Settings views.
// Edits stay here until saved; the bar at the bottom offers to save or discard them.

const { invoke } = window.__TAURI__.core;

export const data = await invoke('load_settings');
let saved = snapshot();

/** Fires `change` after an edit, `reset` after a discard, `saved` after a save. */
export const events = new EventTarget();

function snapshot() {
  return JSON.stringify({ settings: data.settings, presets: data.presets });
}

export const isDirty = () => snapshot() !== saved;

/** The presets as last saved: what conversions use. */
export const savedPresets = () => JSON.parse(saved).presets;

export function changed() {
  events.dispatchEvent(new Event('change'));
}

export async function save() {
  await invoke('save_settings', { settings: data.settings, presets: data.presets });
  saved = snapshot();
  events.dispatchEvent(new Event('saved'));
  changed();
}

export function discard() {
  Object.assign(data, JSON.parse(saved));
  events.dispatchEvent(new Event('reset'));
  changed();
}
