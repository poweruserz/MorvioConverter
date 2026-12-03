import { languages, t, useLanguage } from './i18n.js';

const { invoke } = window.__TAURI__.core;
const { getCurrentWindow } = window.__TAURI__.window;

const data = await invoke('load_settings');
const presets = data.presets;
const typeSettings = data.type_settings; // output extension -> the settings that type uses, at their defaults
let selected = presets.length ? 0 : -1;

// Inputs each output type can take: those of the default presets with that output.
const compatible = {};
for (const preset of data.defaults) {
  compatible[preset.output] = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
}
const CATEGORIES = [
  ['StringAudioName', ['aac', 'aiff', 'ape', 'flac', 'm4a', 'm4b', 'mp3', 'oga', 'ogg', 'opus', 'wav', 'wma']],
  ['StringVideoName', ['3gp', '3gpp', 'avi', 'bik', 'flv', 'm4v', 'mkv', 'mov', 'mp4', 'mpeg', 'mpg', 'ogv', 'rm', 'ts', 'vob', 'webm', 'wmv']],
  ['StringAnimatedImageName', ['gif']],
  ['StringImageName', ['arw', 'avif', 'bmp', 'cr2', 'dds', 'dng', 'exr', 'heic', 'ico', 'jfif', 'jpeg', 'jpg', 'nef', 'png', 'psd', 'raf', 'svg', 'tga', 'tif', 'tiff', 'webp']],
  ['StringDocumentName', ['doc', 'docx', 'odp', 'ods', 'odt', 'pdf', 'ppt', 'pptx', 'xls', 'xlsx']],
];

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

function element(tag, properties = {}, ...children) {
  const node = Object.assign(document.createElement(tag), properties);
  node.append(...children);
  return node;
}

function labelled(key, control, title) {
  return element('label', { title: title ? t(title) : '' }, element('span', { textContent: t(key) }), control);
}

function select(options, value, onChange) {
  const control = element('select', {}, ...options.map(([v, key]) => element('option', { value: v, textContent: t(key) })));
  control.value = value;
  control.addEventListener('change', () => onChange(control.value));
  return control;
}

function renderList() {
  const list = document.getElementById('preset-list');
  list.replaceChildren(
    ...presets.map((preset, index) => {
      const slash = preset.name.lastIndexOf('/');
      const item = element(
        'li',
        { role: 'option', ariaSelected: String(index === selected), tabIndex: 0 },
        element('span', { className: 'folder', textContent: preset.name.slice(0, slash + 1) }),
        preset.name.slice(slash + 1),
      );
      item.addEventListener('click', () => select_(index));
      item.addEventListener('keydown', (event) => event.key === 'Enter' && select_(index));
      return item;
    }),
  );
}

function select_(index) {
  selected = index;
  renderList();
  renderForm();
}

function settingControl(preset, key) {
  const field = FIELDS[key];
  const settings = preset.settings;
  const set = (value) => {
    settings[key] = value;
    if (key === 'audio_encoding_mode') renderForm(); // the bitrate range depends on it
  };
  if (field.check) {
    const box = element('input', { type: 'checkbox', checked: settings[key] });
    box.addEventListener('change', () => set(box.checked));
    return element('label', { className: 'check' }, box, element('span', { textContent: t(field.label) }));
  }
  if (field.text) {
    const input = element('input', { value: settings[key], dir: 'ltr' });
    input.addEventListener('input', () => set(input.value));
    return labelled(field.label, input, field.title);
  }
  if (field.options) {
    const options = field.options(preset.output);
    return labelled(field.label, select(options, settings[key], (v) => set(typeof options[0][0] === 'number' ? Number(v) : v)), field.title);
  }
  const [min, max] = field.range(preset.output, settings);
  const slider = element('input', { type: 'range', min, max, step: field.step ?? 1, value: settings[key] });
  const shown = element('output', { textContent: (field.show ?? String)(settings[key]), dir: 'ltr' });
  slider.addEventListener('input', () => {
    set(Number(slider.value));
    shown.textContent = (field.show ?? String)(Number(slider.value));
  });
  return labelled(field.label, element('span', { className: 'slider' }, slider, shown), field.title);
}

function renderForm() {
  const form = document.getElementById('preset-form');
  const preset = presets[selected];
  if (!preset) {
    form.replaceChildren(element('p', { className: 'empty', textContent: t('NoPresetSelected') }));
    return;
  }
  const name = element('input', { value: preset.name, dir: 'auto' });
  name.addEventListener('input', () => {
    preset.name = name.value;
    renderList();
  });
  const output = select(
    Object.keys(typeSettings).map((ext) => [ext, ext.toUpperCase()]),
    preset.output,
    (value) => {
      // As the C# app: a new output type starts from its own default settings.
      preset.output = value;
      preset.settings = structuredClone(typeSettings[value]);
      preset.inputs = preset.inputs.filter((ext) => compatible[value]?.has(ext));
      renderForm();
    },
  );
  const template = element('input', { value: preset.template, dir: 'ltr' });
  template.addEventListener('input', () => (preset.template = template.value));

  const allowed = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
  const known = new Set(CATEGORIES.flatMap(([, exts]) => exts));
  const groups = [...CATEGORIES, ['StringMiscName', [...allowed].filter((ext) => !known.has(ext))]]
    .map(([key, exts]) => [key, exts.filter((ext) => allowed.has(ext))])
    .filter(([, exts]) => exts.length);
  const inputs = element(
    'fieldset',
    { className: 'inputs' },
    element('legend', { textContent: t('InputFormats') }),
    ...groups.map(([key, exts]) =>
      element(
        'div',
        { className: 'input-group' },
        element('strong', { textContent: t(key) }),
        ...exts.map((ext) => {
          const box = element('input', { type: 'checkbox', checked: preset.inputs.includes(ext) });
          box.addEventListener('change', () => {
            preset.inputs = box.checked ? [...preset.inputs, ext] : preset.inputs.filter((i) => i !== ext);
          });
          return element('label', { className: 'check' }, box, element('span', { textContent: ext }));
        }),
      ),
    ),
  );
  const relevant = Object.keys(FIELDS).filter((key) => key in (typeSettings[preset.output] ?? {}));
  form.replaceChildren(
    labelled('PresetName', name),
    labelled('OutputFormat', output),
    inputs,
    labelled('FileNameTemplate', template, 'OutputFilePathTemplateHelp'),
    ...relevant.map((key) => settingControl(preset, key)),
  );
}

function uniqueName(name) {
  let candidate = name;
  for (let n = 2; presets.some((p) => p.name === candidate); n++) candidate = `${name} (${n})`;
  return candidate;
}

function insert(preset) {
  presets.splice(selected + 1, 0, preset);
  select_(selected + 1);
}

document.getElementById('add').addEventListener('click', () =>
  insert({ name: uniqueName(t('DefaultPresetName')), output: 'mp3', inputs: [], template: '(p)(f)', post_action: 'none', settings: structuredClone(typeSettings.mp3) }),
);
document.getElementById('duplicate').addEventListener('click', () => {
  if (presets[selected]) insert({ ...structuredClone(presets[selected]), name: uniqueName(presets[selected].name) });
});
document.getElementById('remove').addEventListener('click', () => {
  if (!presets[selected]) return;
  presets.splice(selected, 1);
  select_(Math.min(selected, presets.length - 1));
});
for (const [id, step] of [['up', -1], ['down', 1]]) {
  document.getElementById(id).addEventListener('click', () => {
    const target = selected + step;
    if (selected < 0 || target < 0 || target >= presets.length) return;
    [presets[selected], presets[target]] = [presets[target], presets[selected]];
    select_(target);
  });
}

// Application settings.
const settings = data.settings;
const language = document.getElementById('language');
const names = (code) => new Intl.DisplayNames([code], { type: 'language' }).of(code);
language.append(
  element('option', { value: '', textContent: `⟲ ${names(navigator.language)}` }),
  ...(await languages()).map((code) => element('option', { value: code, textContent: names(code) })),
);
language.value = settings.language;
language.addEventListener('change', async () => {
  settings.language = language.value;
  await applyLanguage();
});

const maxSimultaneous = document.getElementById('max-simultaneous');
maxSimultaneous.max = data.cpu_count;
maxSimultaneous.placeholder = Math.max(1, Math.floor(data.cpu_count / 2));
maxSimultaneous.value = settings.max_simultaneous || '';
maxSimultaneous.addEventListener('input', () => (settings.max_simultaneous = Number(maxSimultaneous.value) || 0));

const hardware = document.getElementById('hardware-acceleration');
const HARDWARE = [['off', 'HardwareAccelerationModeOffName'], ['cuda', 'HardwareAccelerationModeCUDAName'], ['amf', 'HardwareAccelerationModeAMFName']];
hardware.addEventListener('change', () => (settings.hardware_acceleration = hardware.value));

const exitWhenDone = document.getElementById('exit-when-done');
exitWhenDone.checked = settings.exit_when_done;
exitWhenDone.addEventListener('change', () => (settings.exit_when_done = exitWhenDone.checked));
const exitDelay = document.getElementById('exit-delay');
exitDelay.value = settings.exit_delay_seconds;
exitDelay.addEventListener('input', () => (settings.exit_delay_seconds = Math.min(10, Math.max(0, Number(exitDelay.value) || 0))));

async function applyLanguage() {
  await useLanguage(settings.language);
  await getCurrentWindow().setTitle(t('Settings'));
  hardware.replaceChildren(...HARDWARE.map(([value, key]) => element('option', { value, textContent: t(key) })));
  hardware.value = settings.hardware_acceleration;
  renderList();
  renderForm();
}

document.getElementById('save').addEventListener('click', async () => {
  const error = document.getElementById('error');
  try {
    await invoke('save_settings', { settings, presets });
    await getCurrentWindow().close();
  } catch (message) {
    error.textContent = `${t('Error')}: ${message}`;
  }
});

if (data.notice) Object.assign(document.getElementById('notice'), { hidden: false, textContent: data.notice });
await applyLanguage();
