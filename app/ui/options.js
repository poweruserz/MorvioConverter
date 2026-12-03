// The Settings view: language, how many files convert at once, the GPU, and exiting when done.

import { element } from './dom.js';
import { languages, t } from './i18n.js';
import { changed, data } from './store.js';

const view = document.getElementById('view-settings');
const codes = await languages();
const languageName = (code) => new Intl.DisplayNames([code], { type: 'language' }).of(code);

/** A settings row: what it is, an optional note under it, and the control. */
function row(labelKey, control, noteKey) {
  const text = element('span', { className: 'setting-text' }, element('span', { className: 'field-label', textContent: t(labelKey) }));
  if (noteKey) text.append(element('span', { className: 'note', textContent: t(noteKey) }));
  return element('label', { className: 'setting' }, text, control);
}

function update(key, value) {
  data.settings[key] = value;
  changed();
}

export function render() {
  const settings = data.settings;

  const language = element(
    'select',
    {},
    element('option', { value: '', textContent: t('SystemLanguage', languageName(navigator.language)) }),
    ...codes.map((code) => element('option', { value: code, textContent: languageName(code) })),
  );
  language.value = settings.language;
  language.addEventListener('change', () => {
    update('language', language.value);
    // The whole window switches at once, so the choice can be judged before saving.
    document.dispatchEvent(new Event('language-changed'));
  });

  const workers = element('input', { type: 'number', min: 1, max: data.cpu_count, placeholder: Math.max(1, Math.floor(data.cpu_count / 2)), value: settings.max_simultaneous || '' });
  workers.addEventListener('input', () => update('max_simultaneous', Math.max(0, Math.min(data.cpu_count, Number(workers.value) || 0))));

  const hardware = element(
    'select',
    {},
    ...[
      ['off', 'HardwareAccelerationModeOffName'],
      ['cuda', 'HardwareAccelerationModeCUDAName'],
      ['amf', 'HardwareAccelerationModeAMFName'],
    ].map(([value, key]) => element('option', { value, textContent: t(key) })),
  );
  hardware.value = settings.hardware_acceleration;
  hardware.addEventListener('change', () => update('hardware_acceleration', hardware.value));

  const exitBox = element('input', { type: 'checkbox', checked: settings.exit_when_done, className: 'switch' });
  const delay = element('input', { type: 'number', min: 0, max: 10, value: settings.exit_delay_seconds, disabled: !settings.exit_when_done });
  exitBox.addEventListener('change', () => {
    update('exit_when_done', exitBox.checked);
    delay.disabled = !exitBox.checked;
  });
  delay.addEventListener('input', () => update('exit_delay_seconds', Math.min(10, Math.max(0, Number(delay.value) || 0))));

  view.replaceChildren(
    element('header', { className: 'view-header' }, element('h1', { textContent: t('NavSettings') })),
    element(
      'div',
      { className: 'settings-list' },
      row('Language', language),
      row('MaximumNumberOfSimultaneousConversions', workers, 'AppliesOnRestart'),
      row('HardwareAccelerationMode', hardware, 'AppliesOnRestart'),
      row('AutomaticallyExitWhenAllConversionsFinished', exitBox),
      row('ExitWaitingDuration', delay),
    ),
  );
}
