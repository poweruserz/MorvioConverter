// The Presets view: the list of presets, and the form for the selected one.

import { element, iconButton } from './dom.js';
import { badge, INPUT_GROUPS } from './formats.js';
import { t } from './i18n.js';
import { changed, data } from './store.js';

const view = document.getElementById('view-presets');
let selected = 0;

// Inputs each output type can take: those of the default presets with that output.
const compatible = {};
for (const preset of data.defaults) {
  compatible[preset.output] = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
}

// Controls for each setting, with the C# app's labels and slider ranges.
const ROTATIONS = [
  [0, 'ZeroDegreesRotationTitle'],
  [90, 'NinetyDegreesRotationTitle'],
  [180, 'OneEightyDegreesRotationTitle'],
  [270, 'TwoSeventyDegreesRotationTitle'],
];
const SPEEDS = ['UltraFast', 'SuperFast', 'VeryFast', 'Faster', 'Fast', 'Medium', 'Slow', 'Slower', 'VerySlow'];
const BITRATES = { Mp3VBR: [65, 245], Mp3CBR: [8, 320], OggVBR: [32, 500], AacVBR: [16, 460] };
// The audio encoder of types whose presets have no encoding setting.
const AUDIO_ENCODER = { aac: 'AacVBR', avi: 'Mp3VBR', mkv: 'AacVBR', mp4: 'AacVBR', ogg: 'OggVBR', ogv: 'OggVBR', webm: 'OggVBR' };
const VIDEO_QUALITY_MAX = { avi: 30, mkv: 51, mp4: 51, ogv: 10, webm: 63 };
const percent = (value) => `${Math.round(value * 100)}%`;
const FIELDS = {
  // In the order the C# app shows them. Scale steps start at the minimum: 0.025 lands on 1 (100%).
  video_quality: { label: 'Quality', title: 'VideoEncodingQualityTooltip', range: (output) => [0, VIDEO_QUALITY_MAX[output] ?? 51] },
  video_encoding_speed: { label: 'EncodingSpeed', title: 'VideoEncodingSpeedTooltip', options: () => SPEEDS.map((s) => [s, `VideoEncodingSpeed${s}Name`]) },
  video_frames_per_second: { label: 'FramesPerSecond', range: () => [1, 30] },
  video_scale: { label: 'Scale', range: () => [0.075, 2], step: 0.025, show: percent },
  video_rotation: { label: 'Rotate', options: () => ROTATIONS },
  image_quality: { label: 'Quality', range: () => [0, 100], step: 5 },
  image_scale: { label: 'Scale', range: () => [0.075, 16], step: 0.025, show: percent },
  image_rotation: { label: 'Rotate', options: () => ROTATIONS },
  image_clamp_size_power_of2: { label: 'ClampToLowestPowerOfTwoSize', check: true },
  enable_audio: { label: 'AudioTitle', check: true },
  audio_encoding_mode: {
    label: 'Encoding',
    options: (output) =>
      output === 'wav'
        ? [['Wav8', 'Wav8bitsDescription'], ['Wav16', 'Wav16bitsDescription'], ['Wav24', 'Wav24bitsDescription'], ['Wav32', 'Wav32bitsDescription']]
        : [['Mp3VBR', 'Mp3VbrDescription'], ['Mp3CBR', 'Mp3CbrDescription']],
  },
  audio_bitrate: {
    label: 'Quality',
    range: (output, settings) => BITRATES[output === 'mp3' ? settings.audio_encoding_mode : AUDIO_ENCODER[output]] ?? [8, 320],
    show: (value) => `${value} kbps`,
  },
  audio_channel_count: { label: 'ChannelCountTitle', title: 'ChannelCountTooltip', options: () => [[0, 'SameChannelCountOption'], [1, 'MonoOption'], [2, 'StereoOption']] },
  enable_ffmpeg_custom_command: { label: 'AdvancedMode', check: true },
  ffmpeg_custom_command: { label: 'FFMPEGCustomArguments', title: 'FFMPEGCustomArgumentsTooltip', text: true },
};

/** A form row: the label (with an optional tooltip) and its control. */
function field(key, control, title) {
  return element('label', { className: 'field', title: title ? t(title) : '' }, element('span', { className: 'field-label', textContent: t(key).replace(/\s*:\s*$/, '') }), control);
}

function select(options, value, onChange) {
  const control = element('select', {}, ...options.map(([v, label]) => element('option', { value: v, textContent: label })));
  control.value = value;
  control.addEventListener('change', () => onChange(control.value));
  return control;
}

function checkbox(key, checked, onChange) {
  const box = element('input', { type: 'checkbox', checked });
  box.addEventListener('change', () => onChange(box.checked));
  return element('label', { className: 'check' }, box, element('span', { textContent: t(key) }));
}

function renderList() {
  const presets = data.presets;
  view.querySelector('.preset-list').replaceChildren(
    ...presets.map((preset, index) => {
      const slash = preset.name.lastIndexOf('/');
      const item = element(
        'li',
        { role: 'option', ariaSelected: String(index === selected), tabIndex: index === selected ? 0 : -1 },
        badge(preset.output),
        element('span', { className: 'preset-label' }, element('span', { className: 'folder', textContent: preset.name.slice(0, slash + 1) }), preset.name.slice(slash + 1)),
      );
      item.addEventListener('click', () => choose(index));
      item.addEventListener('keydown', (event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (step && presets[index + step]) {
          event.preventDefault();
          choose(index + step);
          view.querySelector('.preset-list [aria-selected="true"]')?.focus();
        }
      });
      return item;
    }),
  );
}

function choose(index) {
  selected = index;
  renderList();
  renderForm();
}

function settingControl(preset, key) {
  const spec = FIELDS[key];
  const settings = preset.settings;
  const set = (value) => {
    settings[key] = value;
    changed();
    if (key === 'audio_encoding_mode') renderForm(); // the bitrate range depends on it
  };
  if (spec.check) return checkbox(spec.label, settings[key], set);
  if (spec.text) {
    const input = element('input', { value: settings[key], dir: 'ltr', spellcheck: false });
    input.addEventListener('input', () => set(input.value));
    return field(spec.label, input, spec.title);
  }
  if (spec.options) {
    const options = spec.options(preset.output);
    const numeric = typeof options[0][0] === 'number';
    return field(spec.label, select(options.map(([v, k]) => [v, t(k)]), settings[key], (v) => set(numeric ? Number(v) : v)), spec.title);
  }
  const [min, max] = spec.range(preset.output, settings);
  const show = spec.show ?? String;
  const slider = element('input', { type: 'range', min, max, step: spec.step ?? 1, value: settings[key] });
  const shown = element('output', { textContent: show(settings[key]), dir: 'ltr' });
  slider.addEventListener('input', () => {
    set(Number(slider.value));
    shown.textContent = show(Number(slider.value));
  });
  return field(spec.label, element('span', { className: 'slider' }, slider, shown), spec.title);
}

function renderForm() {
  const form = view.querySelector('.preset-form');
  const preset = data.presets[selected];
  if (!preset) {
    form.replaceChildren(element('p', { className: 'muted', textContent: t('NoPresetSelected') }));
    return;
  }
  const name = element('input', { value: preset.name, dir: 'auto' });
  name.addEventListener('input', () => {
    preset.name = name.value;
    changed();
    renderList();
  });
  const output = select(
    Object.keys(data.type_settings).map((ext) => [ext, ext.toUpperCase()]),
    preset.output,
    (value) => {
      // As the C# app: a new output type starts from its own default settings.
      preset.output = value;
      preset.settings = structuredClone(data.type_settings[value]);
      preset.inputs = preset.inputs.filter((ext) => compatible[value]?.has(ext));
      changed();
      renderList();
      renderForm();
    },
  );
  const template = element('input', { value: preset.template, dir: 'ltr', spellcheck: false });
  template.addEventListener('input', () => {
    preset.template = template.value;
    changed();
  });

  const allowed = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
  const known = new Set(INPUT_GROUPS.flatMap(([, , exts]) => exts));
  const groups = [...INPUT_GROUPS, ['StringMiscName', 'other', [...allowed].filter((ext) => !known.has(ext))]]
    .map(([key, , exts]) => [key, exts.filter((ext) => allowed.has(ext))])
    .filter(([, exts]) => exts.length);
  const inputs = element(
    'fieldset',
    { className: 'inputs' },
    element('legend', { textContent: t('InputFormats') }),
    ...groups.map(([key, exts]) =>
      element(
        'div',
        { className: 'input-group' },
        element('span', { className: 'group-name', textContent: t(key) }),
        element(
          'div',
          { className: 'chips' },
          ...exts.map((ext) => {
            const box = element('input', { type: 'checkbox', checked: preset.inputs.includes(ext) });
            box.addEventListener('change', () => {
              preset.inputs = box.checked ? [...preset.inputs, ext] : preset.inputs.filter((i) => i !== ext);
              changed();
            });
            return element('label', { className: 'chip' }, box, element('span', { textContent: ext }));
          }),
        ),
      ),
    ),
  );
  const relevant = Object.keys(FIELDS).filter((key) => key in (data.type_settings[preset.output] ?? {}));
  form.replaceChildren(
    field('PresetName', name),
    field('OutputFormat', output),
    field('FileNameTemplate', template, 'OutputFilePathTemplateHelp'),
    ...relevant.map((key) => settingControl(preset, key)),
    inputs,
  );
}

function uniqueName(name) {
  let candidate = name;
  for (let n = 2; data.presets.some((p) => p.name === candidate); n++) candidate = `${name} (${n})`;
  return candidate;
}

function insert(preset) {
  data.presets.splice(selected + 1, 0, preset);
  changed();
  choose(selected + 1);
}

function move(step) {
  const presets = data.presets;
  const target = selected + step;
  if (!presets[selected] || !presets[target]) return;
  [presets[selected], presets[target]] = [presets[target], presets[selected]];
  changed();
  choose(target);
}

/** Builds the view again: after the language changed or edits were discarded. */
export function render() {
  selected = Math.min(selected, data.presets.length - 1);
  const current = () => data.presets[selected];
  const toolbar = element(
    'div',
    { className: 'toolbar' },
    iconButton('plus', t('AddNewPreset'), () =>
      insert({ name: uniqueName(t('DefaultPresetName')), output: 'mp3', inputs: [], template: '(p)(f)', post_action: 'none', settings: structuredClone(data.type_settings.mp3) }),
    { iconOnly: true }),
    iconButton('copy', t('DuplicatePreset'), () => current() && insert({ ...structuredClone(current()), name: uniqueName(current().name) }), { iconOnly: true }),
    iconButton('up', t('MoveUpSelectedPreset'), () => move(-1), { iconOnly: true }),
    iconButton('down', t('MoveDownSelectedPreset'), () => move(1), { iconOnly: true }),
    iconButton('trash', t('RemoveSelectedPreset'), () => {
      if (!current()) return;
      data.presets.splice(selected, 1);
      changed();
      choose(Math.min(selected, data.presets.length - 1));
    }, { iconOnly: true, className: 'danger' }),
  );
  const notice = data.notice ? element('p', { className: 'notice', textContent: data.notice }) : '';
  view.replaceChildren(
    element('header', { className: 'view-header' }, element('h1', { textContent: t('NavPresets') })),
    notice,
    element(
      'div',
      { className: 'preset-columns' },
      element('div', { className: 'preset-side' }, element('ul', { className: 'preset-list', role: 'listbox', ariaLabel: t('ConversionPresets') }), toolbar),
      element('div', { className: 'preset-form' }),
    ),
  );
  renderList();
  renderForm();
}
