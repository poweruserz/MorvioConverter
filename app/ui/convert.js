// The Convert view: files the user added (each with a chosen format), then their conversions.

import { element, icon, iconButton } from './dom.js';
import { badge, extensionOf, fileName } from './formats.js';
import { formatPercent, formatSize, t } from './i18n.js';
import { events, savedPresets } from './store.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open } = window.__TAURI__.dialog;
const { getCurrentWebview } = window.__TAURI__.webview;

const list = document.getElementById('rows');
const hero = document.getElementById('drop-hero');
const queue = document.getElementById('queue');
const overlay = document.getElementById('drop-overlay');

/** A file in the list: `job` is null until it is converted. */
const rows = [];
const ACTIVE = ['queued', 'running'];
const FINISHED = ['done', 'failed', 'cancelled'];
// Formats most people want, so a new kind of file starts with one of them.
const POPULAR = ['mp4', 'mp3', 'jpg', 'png', 'pdf'];
const CHOICES_KEY = 'morvio.formatChoices';
const choices = JSON.parse(localStorage.getItem(CHOICES_KEY) ?? '{}');

let outputs = new Map();
const readOutputs = () => (outputs = new Map(savedPresets().map((p) => [p.name, p.output])));
readOutputs();

const shortName = (name) => name.slice(name.lastIndexOf('/') + 1);
const arrow = () => (document.documentElement.dir === 'rtl' ? '←' : '→');

/** The format a file starts with: the last one picked for its extension, else a popular one. */
function defaultPreset(ext, names) {
  if (names.includes(choices[ext])) return choices[ext];
  const rank = (name) => {
    const index = POPULAR.indexOf(outputs.get(name));
    return index < 0 ? POPULAR.length : index;
  };
  return names.reduce((best, name) => (rank(name) < rank(best) ? name : best), names[0]) ?? null;
}

/** Adds files and folders (opened recursively); a file already waiting is not added twice. */
export async function addPaths(paths) {
  if (!paths.length) return;
  invoke('keep_open');
  const waiting = new Set(rows.filter((row) => !row.job).map((row) => row.path));
  for (const info of await invoke('inspect', { paths })) {
    if (waiting.has(info.path)) continue;
    waiting.add(info.path);
    mount({ path: info.path, size: info.size, presets: info.presets, preset: defaultPreset(extensionOf(info.path), info.presets), job: null });
  }
  refresh();
}

async function pickFiles() {
  const paths = await open({ multiple: true, directory: false, title: t('AddFiles') });
  if (paths) await addPaths([paths].flat());
}

function mount(row) {
  row.element = element('li', { className: 'row' });
  rows.push(row);
  list.append(row.element);
  update(row);
  row.element.scrollIntoView({ block: 'nearest' });
}

function stateOf(row) {
  if (row.job) return row.job.state;
  return row.preset ? 'waiting' : 'unsupported';
}

function metaText(row) {
  const job = row.job;
  switch (stateOf(row)) {
    case 'waiting':
      return formatSize(row.size);
    case 'unsupported':
      return t('NoPreset', `.${extensionOf(row.path)}`);
    case 'queued':
      return t('ConversionStateInQueue');
    case 'running':
      return job.step === 'Reading image' ? t('ConversionStateReadIntputImage') : t('Converting', formatPercent(job.progress));
    case 'done':
      return `${formatSize(job.input_size)} ${arrow()} ${formatSize(job.output_size)}`;
    case 'cancelled':
      return t('ErrorCanceled');
    default:
      return `${t('ConversionStateFailed')}: ${job.error}`;
  }
}

/** Redraws a row; a progress tick only updates its text and bar, so focus stays put. */
function update(row) {
  const li = row.element;
  const state = stateOf(row);
  if (li.dataset.state === state && row.job) {
    li.querySelector('.meta').textContent = metaText(row);
    const bar = li.querySelector('progress');
    if (bar) bar.value = row.job.progress;
    return;
  }
  li.dataset.state = state;
  const job = row.job;
  const name = state === 'done' && job.outputs.length ? fileName(job.outputs[0]) : fileName(row.path);
  const info = element(
    'div',
    { className: 'info' },
    element('div', { className: 'name', textContent: name, title: job?.outputs[0] ?? row.path }),
    element('div', { className: 'meta', textContent: metaText(row) }),
  );
  if (ACTIVE.includes(state)) info.append(element('progress', { max: 1, value: job.progress }));

  const target = job
    ? badge(outputs.get(job.preset) ?? extensionOf(job.outputs[0] ?? ''), 'solid')
    : row.preset
      ? formatButton(row)
      : element('span');

  const actions = element('div', { className: 'actions' });
  if (!job) actions.append(iconButton('x', t('RemoveFile'), () => remove(row), { iconOnly: true }));
  else if (ACTIVE.includes(state)) actions.append(iconButton('x', t('CancelJobTooltip'), () => invoke('cancel', { id: job.id }), { iconOnly: true }));
  else if (state === 'done') {
    actions.append(
      iconButton('folder', t('ShowInFolder'), () => invoke('reveal', { id: job.id }), { className: 'ghost' }),
      iconButton('open', t('OpenFile'), () => invoke('open_output', { id: job.id }), { iconOnly: true }),
    );
  }
  const status = state === 'done' ? icon('check') : element('span', { className: 'arrow', textContent: state === 'unsupported' ? '' : arrow() });
  li.replaceChildren(badge(extensionOf(row.path)), info, status, target, actions);
}

function formatButton(row) {
  const button = element(
    'button',
    { className: 'format-button', type: 'button', title: t('ChooseFormat'), ariaHasPopup: 'dialog' },
    badge(outputs.get(row.preset) ?? '', 'solid'),
    element('span', { className: 'preset-name', textContent: row.preset }),
    icon('chevron'),
  );
  button.addEventListener('click', () => openPicker(row, button));
  return button;
}

function remove(row) {
  rows.splice(rows.indexOf(row), 1);
  row.element.remove();
  refresh();
}

let closePicker = () => {};

/** The format tiles for one file; picking one can apply to every waiting file of the same type. */
function openPicker(row, anchor) {
  closePicker();
  const ext = extensionOf(row.path);
  const others = rows.filter((r) => !r.job && r !== row && extensionOf(r.path) === ext);
  const sameForAll = element('input', { type: 'checkbox', checked: true });
  // Presets in folders (Scale 75%/To Mp4) go under their folder's name, after the others.
  const folders = new Map();
  for (const name of row.presets) {
    const folder = name.slice(0, name.lastIndexOf('/') + 1);
    folders.set(folder, [...(folders.get(folder) ?? []), name]);
  }
  const tiles = [];
  const groups = [...folders].map(([folder, names]) => {
    const group = element('div', { className: folder ? 'tiles compact' : 'tiles' });
    for (const name of names) {
      const tile = element(
        'button',
        { className: 'tile', type: 'button', ariaPressed: String(name === row.preset), title: name },
        badge(outputs.get(name) ?? '', folder ? '' : 'big'),
        element('span', { className: 'tile-name', textContent: shortName(name) }),
      );
      tile.addEventListener('click', () => choose(name));
      tiles.push(tile);
      group.append(tile);
    }
    return folder ? element('section', {}, element('h3', { textContent: folder.slice(0, -1) }), group) : group;
  });
  const panel = element(
    'div',
    { className: 'picker', role: 'dialog', ariaLabel: t('ChooseFormat') },
    element('h2', { textContent: t('ChooseFormat') }),
    element('div', { className: 'picker-scroll' }, ...groups),
  );
  if (others.length) panel.append(element('label', { className: 'check' }, sameForAll, element('span', { textContent: t('SameForAll', `.${ext}`) })));

  function choose(name) {
    for (const r of sameForAll.checked ? [row, ...others] : [row]) {
      if (r.presets.includes(name)) {
        r.preset = name;
        update(r);
      }
    }
    choices[ext] = name;
    localStorage.setItem(CHOICES_KEY, JSON.stringify(choices));
    closePicker();
    row.element.querySelector('.format-button')?.focus();
  }

  const onPointer = (event) => !panel.contains(event.target) && !anchor.contains(event.target) && closePicker();
  const onKey = (event) => {
    if (event.key !== 'Escape') return;
    closePicker();
    anchor.focus();
  };
  closePicker = () => {
    panel.remove();
    document.removeEventListener('pointerdown', onPointer);
    document.removeEventListener('keydown', onKey);
    closePicker = () => {};
  };
  document.addEventListener('pointerdown', onPointer);
  document.addEventListener('keydown', onKey);
  document.body.append(panel);

  // Below the button, or above it when there is no room; inside the window either way.
  const box = anchor.getBoundingClientRect();
  const width = panel.offsetWidth;
  const height = panel.offsetHeight;
  const rtl = document.documentElement.dir === 'rtl';
  const left = rtl ? box.left : box.right - width;
  panel.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
  const below = box.bottom + 6;
  panel.style.top = `${below + height > innerHeight - 8 ? Math.max(8, box.top - height - 6) : below}px`;
  (tiles.find((tile) => tile.ariaPressed === 'true') ?? tiles[0])?.focus();
}

async function convertAll() {
  const ready = rows.filter((row) => !row.job && row.preset);
  if (!ready.length) return;
  for (const row of ready) row.starting = true;
  const button = document.getElementById('convert-all');
  button.disabled = true;
  await invoke('convert', { files: ready.map((row) => ({ path: row.path, preset: row.preset })) });
  // Events may have arrived before the answer, or not yet: the list settles which row is which.
  for (const job of await invoke('jobs')) onJob(job);
  refresh();
}

/** A conversion changed: the row that started it shows it; a right-click job gets a new row. */
function onJob(job) {
  let row =
    rows.find((r) => r.job?.id === job.id) ??
    rows.find((r) => r.starting && !r.job && r.path === job.input && r.preset === job.preset);
  if (!row) {
    row = { path: job.input, size: job.input_size, presets: [], preset: job.preset, job: null };
    mount(row);
  }
  if (row.job && row.job.revision > job.revision) return;
  row.starting = false;
  row.job = job;
  update(row);
  refresh();
}

async function clearFinished() {
  await invoke('clear_finished');
  for (const row of rows.filter((r) => r.job && FINISHED.includes(r.job.state))) remove(row);
}

function refresh() {
  hero.hidden = rows.length > 0;
  queue.hidden = rows.length === 0;
  const ready = rows.filter((row) => !row.job && row.preset).length;
  document.getElementById('ready-count').textContent = ready ? t('ReadyCount', ready) : '';
  const convert = document.getElementById('convert-all');
  convert.disabled = ready === 0;
  document.getElementById('clear-finished').hidden = !rows.some((row) => row.job && FINISHED.includes(row.job.state));
  const active = rows.filter((row) => row.job && ACTIVE.includes(row.job.state)).length;
  const count = document.getElementById('active-count');
  count.hidden = active === 0;
  count.textContent = active;
}

/** Redraws everything, after the language changed. */
export function render() {
  for (const row of rows) {
    row.element.dataset.state = '';
    update(row);
  }
  refresh();
}

// After presets are saved, waiting files get the formats that now apply to them.
events.addEventListener('saved', async () => {
  readOutputs();
  const waiting = rows.filter((row) => !row.job);
  if (!waiting.length) return;
  const infos = new Map((await invoke('inspect', { paths: waiting.map((row) => row.path) })).map((info) => [info.path, info]));
  for (const row of waiting) {
    row.presets = infos.get(row.path)?.presets ?? [];
    if (!row.presets.includes(row.preset)) row.preset = defaultPreset(extensionOf(row.path), row.presets);
    row.element.dataset.state = '';
    update(row);
  }
  refresh();
});

for (const button of document.querySelectorAll('[data-action="add-files"]')) button.addEventListener('click', pickFiles);
document.getElementById('convert-all').addEventListener('click', convertAll);
document.getElementById('clear-finished').addEventListener('click', clearFinished);
document.addEventListener('keydown', (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'o') {
    event.preventDefault();
    pickFiles();
  }
});

await getCurrentWebview().onDragDropEvent(({ payload }) => {
  const dragging = payload.type === 'enter' || payload.type === 'over';
  hero.classList.toggle('dragging', dragging);
  overlay.hidden = !dragging || rows.length === 0;
  if (payload.type === 'drop') {
    document.dispatchEvent(new CustomEvent('show-view', { detail: 'convert' }));
    addPaths(payload.paths);
  }
});
await listen('job', (event) => onJob(event.payload));
for (const job of await invoke('jobs')) onJob(job);
refresh();
