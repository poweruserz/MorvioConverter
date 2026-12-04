// The Settings view: language, how many files convert at once, the GPU, exiting when done, and
// Explorer's right-click menu.

import { element } from './dom.js';
import { languages, t } from './i18n.js';
import { changed, data } from './store.js';

const { invoke } = window.__TAURI__.core;
const view = document.getElementById('view-settings');
// Whether the right-click menu is on; null where the app has none (not Windows, no DLL).
let shellMenu = await invoke('shell_menu');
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

  // Applied at once, not with the save bar: it changes Explorer, not the settings file.
  const menuBox = element('input', { type: 'checkbox', checked: Boolean(shellMenu), className: 'switch' });
  const menuRow = row('ShellMenu', menuBox, 'ShellMenuNote');
  menuBox.addEventListener('change', async () => {
    menuBox.disabled = true;
    try {
      await invoke('set_shell_menu', { on: menuBox.checked });
      shellMenu = menuBox.checked;
    } catch (message) {
      menuBox.checked = shellMenu;
      menuRow.querySelector('.note').textContent = String(message);
    }
    menuBox.disabled = false;
  });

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
      ...(shellMenu === null ? [] : [menuRow]),
    ),
  );
}
