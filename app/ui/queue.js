// The queue column: the files by state, each with a thumbnail, its facts, progress or result.

import { element, icon, iconButton } from './dom.js';
import { fileName } from './formats.js';
import { formatPercent, formatSize, list as listText, t } from './i18n.js';
import { formatTick } from './timecode.js';
import * as studio from './studio.js';
import { perFrame } from './scheduler.js';
import { groupOf } from './studio-pure.js';

const { invoke } = window.__TAURI__.core;

const column = document.getElementById('queue');
const GROUP_KEYS = { waiting: 'QueueWaiting', converting: 'QueueConverting', done: 'QueueDone', failed: 'QueueFailed' };
const rows = new Map();
let list = null;

const arrow = () => (document.documentElement.dir === 'rtl' ? '←' : '→');

function thumb(file) {
  const box = element('span', { className: 'thumb' });
  box.dataset.kind = file.kind ?? '';
  if (file.thumb) box.append(element('img', { src: file.thumb, alt: '' }));
  else box.append(element('span', { textContent: file.ext.toUpperCase() }));
  return box;
}

/** Size, then length or pages once known: `1,2 GB, 03:42`. */
export function factsLine(file) {
  const parts = [formatSize(file.size)];
  const facts = file.facts;
  if (facts?.duration) parts.push(formatTick(facts.duration));
  if (facts?.pages) parts.push(t(facts.pages === 1 ? 'PageCountOne' : 'PageCount', facts.pages));
  return listText(parts);
}

function metaText(file) {
  const job = file.job;
  switch (groupOf(file)) {
    case 'waiting':
      return file.recipe ? factsLine(file) : t('NoPreset', `.${file.ext}`);
    case 'converting':
      if (job.state === 'queued') return t('ConversionStateInQueue');
      return job.step === 'Reading image' ? t('ConversionStateReadIntputImage') : t('Converting', formatPercent(job.progress));
    case 'done':
      return `${formatSize(job.input_size)} ${arrow()} ${formatSize(job.output_size)}`;
    default:
      return job.state === 'cancelled' ? t('ErrorCanceled') : `${t('ConversionStateFailed')}: ${failure(job)}`;
  }
}

/** Why `job` failed, in the user's language when the app words it. */
const failure = (job) => (job.reason ? t(job.reason.key, ...job.reason.sizes.map(formatSize)) : job.error);

function actions(file) {
  const group = groupOf(file);
  if (group === 'converting') {
    return [iconButton('x', t('CancelJobTooltip'), (event) => (event.stopPropagation(), studio.cancel(file)), { iconOnly: true, className: 'ghost' })];
  }
  if (group === 'done') {
    const id = file.job.id;
    return [
      iconButton('folder', t('ShowInFolder'), (event) => (event.stopPropagation(), invoke('reveal', { id })), { iconOnly: true, className: 'ghost' }),
      iconButton('open', t('OpenFile'), (event) => (event.stopPropagation(), invoke('open_output', { id })), { iconOnly: true, className: 'ghost' }),
    ];
  }
  return [iconButton('x', t('RemoveFile'), (event) => (event.stopPropagation(), studio.remove([file.id])), { iconOnly: true, className: 'ghost' })];
}

function row(file) {
  const group = groupOf(file);
  const name = group === 'done' && file.job.outputs.length === 1 ? fileName(file.job.outputs[0]) : fileName(file.path);
  const meta = element('span', { className: 'item-meta', textContent: metaText(file) });
  if (group === 'failed') meta.title = failure(file.job);
  const text = element('span', { className: 'item-text' }, element('span', { className: 'item-name', textContent: name, title: file.path }), meta);
  if (group === 'converting' && file.job.state === 'running') {
    const bar = element('span', { className: 'progress' }, element('i'));
    bar.style.setProperty('--done', `${Math.round(file.job.progress * 100)}%`);
    text.append(bar);
  }
  const end = element('span', { className: 'item-actions' }, ...actions(file));
  if (group === 'done') end.prepend(element('span', { className: 'done-mark' }, icon('check')));
  const item = element('div', { className: 'item', role: 'option', tabIndex: -1 }, thumb(file), text, end);
  item.dataset.id = file.id;
  item.dataset.group = group;
  if (!file.recipe && group === 'waiting') item.classList.add('unsupported');
  item.ariaSelected = String(studio.selection.has(file.id));
  return item;
}

function heading(group, count) {
  const head = element('div', { className: 'group', role: 'presentation' }, element('span', { textContent: t(GROUP_KEYS[group]) }), element('span', { className: 'count', textContent: count }));
  if (group === 'done' || group === 'failed') {
    head.append(element('button', { className: 'ghost link', type: 'button', textContent: t('ClearFinished'), onclick: () => studio.clearFinished() }));
  }
  return head;
}

/** Redraws the column. */
export function render() {
  const hadFocus = column.contains(document.activeElement);
  rows.clear();
  list = element('div', { className: 'items', role: 'listbox', ariaMultiSelectable: 'true', ariaLabel: t('QueueTitle') });
  const ordered = studio.ordered();
  for (const group of ['waiting', 'converting', 'done', 'failed']) {
    const members = ordered.filter((file) => groupOf(file) === group);
    if (!members.length) continue;
    list.append(heading(group, members.length));
    for (const file of members) {
      const item = row(file);
      rows.set(file.id, item);
      list.append(item);
    }
  }
  const focusTarget = rows.get(studio.selected()[0]?.id) ?? list.querySelector('.item');
  if (focusTarget) focusTarget.tabIndex = 0;

  const add = element('button', { type: 'button', onclick: studio.pickFiles }, icon('plus'), element('span', { textContent: t('AddFiles') }));
  column.replaceChildren(
    element('header', { className: 'column-head' }, element('h2', { textContent: t('QueueTitle') }), add),
    list,
    element('div', { className: 'drop-hint', textContent: t('DropTitle') }),
  );
  if (hadFocus) focusTarget?.focus();
}

/** Redraws one file's row, keeping focus on it. */
function refreshRow(id) {
  const old = rows.get(id);
  const file = studio.byId(id);
  if (!old || !file) return render();
  if (old.dataset.group !== groupOf(file)) return render();
  const fresh = row(file);
  fresh.tabIndex = old.tabIndex;
  const focused = document.activeElement === old;
  old.replaceWith(fresh);
  rows.set(id, fresh);
  if (focused) fresh.focus();
}

function moveSelection(step, range) {
  const ids = studio.ordered().map((file) => file.id);
  const current = Number(document.activeElement?.dataset?.id ?? studio.selected()[0]?.id);
  const next = ids[Math.min(ids.length - 1, Math.max(0, ids.indexOf(current) + step))];
  if (next === undefined) return;
  studio.select(next, { range });
  rows.get(next)?.focus();
}

column.addEventListener('click', (event) => {
  const item = event.target.closest('.item');
  if (!item) return;
  studio.select(Number(item.dataset.id), { extend: event.ctrlKey || event.metaKey, range: event.shiftKey });
  rows.get(Number(item.dataset.id))?.focus();
});
column.addEventListener('keydown', (event) => {
  if (!event.target.closest('.items')) return;
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    moveSelection(event.key === 'ArrowDown' ? 1 : -1, event.shiftKey);
  } else if (event.key === 'Delete' || event.key === 'Backspace') {
    event.preventDefault();
    studio.remove([...studio.selection]);
  }
});

studio.events.addEventListener('files', render);
studio.events.addEventListener('moved', perFrame(render));
studio.events.addEventListener('file', (event) => refreshRow(event.detail));
studio.events.addEventListener('preview', (event) => refreshRow(event.detail));
studio.events.addEventListener('select', () => {
  for (const [id, item] of rows) {
    item.ariaSelected = String(studio.selection.has(id));
    item.tabIndex = -1;
  }
  const first = rows.get(studio.selected()[0]?.id);
  if (first) first.tabIndex = 0;
});
