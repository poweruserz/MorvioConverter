// The History view: every finished conversion, newest first, grouped by day.

import { element, iconButton } from './dom.js';
import { extensionOf, fileName, kindOf } from './formats.js';
import { currentLocale, formatSize, list, t } from './i18n.js';
import { limit } from './scheduler.js';
import { daysAgo } from './timecode.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const view = document.getElementById('view-history');
const thumbSlot = limit(3);
const arrow = () => (document.documentElement.dir === 'rtl' ? '←' : '→');

function dayTitle(seconds) {
  const days = daysAgo(seconds);
  if (days === 0) return t('HistoryToday');
  if (days === 1) return t('HistoryYesterday');
  return new Intl.DateTimeFormat(currentLocale(), { dateStyle: 'long' }).format(seconds * 1000);
}

/** The output's picture, asked for once the row scrolls into sight. */
const thumbs = new IntersectionObserver((seen) => {
  for (const { isIntersecting, target } of seen) {
    if (!isIntersecting) continue;
    thumbs.unobserve(target);
    thumbSlot(() => invoke('thumbnail', { path: target.dataset.path }).catch(() => '')).then((src) => {
      if (src) target.replaceChildren(element('img', { src, alt: '' }));
    });
  }
});

function row(entry) {
  const output = entry.outputs[0] ?? entry.input;
  const ext = extensionOf(output);
  const box = element('span', { className: 'thumb' }, element('span', { textContent: ext.toUpperCase() }));
  box.dataset.kind = kindOf(ext);
  if (!entry.missing) {
    box.dataset.path = output;
    thumbs.observe(box);
  }
  const time = new Intl.DateTimeFormat(currentLocale(), { timeStyle: 'short' }).format(entry.finished * 1000);
  const meta = entry.missing ? t('HistoryMissing') : `${formatSize(entry.input_size)} ${arrow()} ${formatSize(entry.output_size)}`;
  const text = element(
    'span',
    { className: 'item-text' },
    element('span', { className: 'item-name', textContent: fileName(output), title: output }),
    element('span', { className: 'item-meta', textContent: list([fileName(entry.input), entry.recipe]) }),
  );
  const actions = [];
  if (!entry.missing) {
    actions.push(
      iconButton('folder', t('ShowInFolder'), () => invoke('reveal_path', { path: output }), { iconOnly: true, className: 'ghost' }),
      iconButton('open', t('OpenFile'), () => invoke('open_path', { path: output }), { iconOnly: true, className: 'ghost' }),
    );
  }
  actions.push(iconButton('x', t('HistoryForget'), () => invoke('forget', { id: entry.id }).then(render), { iconOnly: true, className: 'ghost' }));
  const item = element(
    'div',
    { className: `item${entry.missing ? ' missing' : ''}` },
    box,
    text,
    element('span', { className: 'history-sizes', textContent: meta }),
    element('span', { className: 'history-time muted', textContent: time }),
    element('span', { className: 'item-actions' }, ...actions),
  );
  return item;
}

export async function render() {
  const entries = await invoke('history');
  const header = element('header', { className: 'page-header' }, element('h1', { textContent: t('NavHistory') }));
  if (entries.length === 0) {
    view.replaceChildren(header, element('p', { className: 'muted history-empty', textContent: t('HistoryEmpty') }));
    return;
  }
  const days = [];
  for (const entry of entries) {
    const title = dayTitle(entry.finished);
    if (days.at(-1)?.title !== title) days.push({ title, entries: [] });
    days.at(-1).entries.push(entry);
  }
  const list = element(
    'div',
    { className: 'history' },
    ...days.flatMap((day) => [element('h2', { className: 'group', textContent: day.title }), ...day.entries.map(row)]),
  );
  view.replaceChildren(header, list);
}

// A file finishing while the History is open shows up at once.
await listen('job', ({ payload }) => {
  if (payload.state === 'done' && !view.hidden) render();
});
