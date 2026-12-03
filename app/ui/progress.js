import { t, translate, useLanguage } from './i18n.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const list = document.getElementById('jobs');
const rows = new Map();
// The step names morvio-core reports, to the C# app's state texts.
const STEPS = {
  Conversion: 'ConversionStateConversion',
  'Indexing colors': 'ConversionStateConversion',
  'Reading image': 'ConversionStateReadIntputImage',
};
const fileName = (path) => path.split(/[\\/]/).pop();

function stateText(job) {
  switch (job.state) {
    case 'queued':
      return t('ConversionStateInQueue');
    case 'running':
      return t(STEPS[job.step] ?? 'ConversionStatePrepareConversion');
    case 'done':
      return t('ConversionStateDone');
    case 'cancelled':
      return t('ErrorCanceled');
    default:
      return `${t('ConversionStateFailed')}: ${job.error}`;
  }
}

function render(job) {
  let row = rows.get(job.id);
  if (!row) {
    row = document.getElementById('job').content.firstElementChild.cloneNode(true);
    translate(row);
    row.querySelector('.cancel').addEventListener('click', () => invoke('cancel', { id: job.id }));
    rows.set(job.id, row);
    list.append(row);
    row.scrollIntoView({ block: 'nearest' });
  }
  // Events and the initial list can arrive out of order; keep the newest.
  if (Number(row.dataset.revision) > job.revision) return;
  row.dataset.revision = job.revision;
  row.dataset.state = job.state;
  const extra = job.outputs.length > 1 ? ` (+${job.outputs.length - 1})` : '';
  row.querySelector('.name').textContent = fileName(job.outputs[0] ?? job.input) + extra;
  // The label goes in the tooltip: some translations (tr, ja) expect the file name before it.
  Object.assign(row.querySelector('.from'), { textContent: `${fileName(job.input)} · ${job.preset}`, title: t('ConvertedFrom') });
  row.querySelector('progress').value = job.progress;
  row.querySelector('.state').textContent = stateText(job);
  row.querySelector('.cancel').hidden = !['queued', 'running'].includes(job.state);
}

function showCountdown(seconds) {
  document.getElementById('countdown').textContent =
    seconds > 1 ? t('ApplicationWillTerminateInMultipleSeconds', seconds) : seconds === 1 ? t('ApplicationWillTerminateInOneSecond') : '';
}

await useLanguage(await invoke('language'));
await listen('job', (event) => render(event.payload));
await listen('exit-countdown', (event) => showCountdown(event.payload));
for (const job of await invoke('jobs')) render(job);
document.getElementById('open-settings').addEventListener('click', () => invoke('open_settings'));
