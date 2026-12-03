// A recipe (a preset) seen as the steps it applies, in the order they run. Pure rules, no window,
// so `node --test` can check them. `defaults` is the output type's default settings
// (`data.type_settings[output]`): which settings exist for that output and their starting values.
// `video_max_height` and `target_size` are optional: missing means 0, and clearing deletes them.

export const STEP_IDS = ['resize', 'rotate', 'format', 'sound', 'fit', 'save'];
export const FIT_OUTPUTS = ['mp4', 'mkv', 'webm', 'mp3', 'aac', 'ogg'];
const VIDEO_OUTPUTS = ['avi', 'gif', 'mkv', 'mp4', 'ogv', 'webm'];
const CODECS = { avi: ['MPEG-4', 'MP3'], mkv: ['H.264', 'AAC'], mp4: ['H.264', 'AAC'], ogv: ['Theora', 'Vorbis'], webm: ['VP9', 'Vorbis'] };
const LOSSLESS = ['flac', 'png', 'wav'];
export const DEFAULT_TEMPLATE = '(p)(f)';
export const ROTATION_KEYS = { 0: 'ZeroDegreesRotationTitle', 90: 'NinetyDegreesRotationTitle', 180: 'OneEightyDegreesRotationTitle', 270: 'TwoSeventyDegreesRotationTitle' };

const has = (defaults, key) => key in defaults;
const value = (settings, key) => settings[key] ?? 0;
const rotation = (settings) => value(settings, 'video_rotation') || value(settings, 'image_rotation');

/** Whether `step` can be part of `preset`, given its output's default settings. */
export function applies(step, preset, defaults) {
  switch (step) {
    case 'resize':
      return has(defaults, 'video_scale') || has(defaults, 'image_scale');
    case 'rotate':
      return has(defaults, 'video_rotation') || has(defaults, 'image_rotation');
    case 'sound':
      return has(defaults, 'enable_audio') || has(defaults, 'audio_channel_count');
    case 'fit':
      return FIT_OUTPUTS.includes(preset.output);
    default:
      return true;
  }
}

/** Whether `step` changes anything from the output's defaults. */
function used(step, preset, defaults) {
  const s = preset.settings;
  const differs = (key) => has(defaults, key) && s[key] !== defaults[key];
  switch (step) {
    case 'resize':
      return differs('video_scale') || differs('image_scale') || value(s, 'image_maximum_size') > 0 || value(s, 'video_max_height') > 0;
    case 'rotate':
      return rotation(s) !== 0;
    case 'sound':
      return differs('enable_audio') || value(s, 'audio_channel_count') !== 0;
    case 'fit':
      return value(s, 'target_size') > 0;
    default:
      return true;
  }
}

/** The steps `preset` shows: format and save always, the others when they change something. */
export function stepsOf(preset, defaults) {
  if (preset.settings.enable_ffmpeg_custom_command) return ['custom'];
  return STEP_IDS.filter((step) => applies(step, preset, defaults) && used(step, preset, defaults));
}

/** The steps that could be added to `preset`. */
export function addable(preset, defaults) {
  if (preset.settings.enable_ffmpeg_custom_command) return [];
  const shown = stepsOf(preset, defaults);
  return STEP_IDS.filter((step) => !shown.includes(step) && applies(step, preset, defaults));
}

/** Puts `step`'s settings back to the output's defaults. */
export function clearStep(step, preset, defaults) {
  const s = preset.settings;
  const reset = (key) => {
    if (has(defaults, key)) s[key] = structuredClone(defaults[key]);
  };
  switch (step) {
    case 'resize':
      reset('video_scale');
      reset('image_scale');
      reset('image_maximum_size');
      delete s.video_max_height;
      break;
    case 'rotate':
      reset('video_rotation');
      reset('image_rotation');
      break;
    case 'sound':
      reset('enable_audio');
      reset('audio_channel_count');
      break;
    case 'fit':
      delete s.target_size;
      break;
    case 'custom':
      s.enable_ffmpeg_custom_command = false;
      break;
  }
}

/** The scale setting `defaults` use: video or image. */
export const scaleKey = (defaults) => (has(defaults, 'video_scale') ? 'video_scale' : 'image_scale');
/** The rotation setting `defaults` use: video or image. */
export const rotationKey = (defaults) => (has(defaults, 'video_rotation') ? 'video_rotation' : 'image_rotation');

/** What `step` does to `preset`, as a text key and its values; `bytes` marks a size to format. */
export function summary(step, preset, defaults) {
  const s = preset.settings;
  const output = preset.output.toUpperCase();
  switch (step) {
    case 'resize':
      if (value(s, 'video_max_height') > 0) return { key: 'ResizeFitHeight', values: [s.video_max_height] };
      if (value(s, 'image_maximum_size') > 0) return { key: 'ResizeMaxSize', values: [s.image_maximum_size] };
      return { key: 'ResizePercent', values: [Math.round(value(s, scaleKey(defaults)) * 100)] };
    case 'rotate':
      return { key: ROTATION_KEYS[rotation(s)] ?? ROTATION_KEYS[0], values: [] };
    case 'sound':
      if (has(defaults, 'enable_audio') && !s.enable_audio) return { key: 'SoundRemoved', values: [] };
      return { key: { 1: 'MonoOption', 2: 'StereoOption' }[value(s, 'audio_channel_count')] ?? 'SoundKept', values: [] };
    case 'fit':
      return { key: 'FitAtMost', values: [value(s, 'target_size')], bytes: true };
    case 'save':
      return preset.template === DEFAULT_TEMPLATE ? { key: 'SaveNextToOriginal', values: [] } : { key: 'SaveTemplate', values: [preset.template] };
    case 'custom':
      return { key: 'CustomCommandSummary', values: [s.ffmpeg_custom_command] };
    default:
      return formatSummary(preset, output, defaults);
  }
}

function formatSummary(preset, output, defaults) {
  const s = preset.settings;
  if (CODECS[preset.output]) {
    const [video, audio] = CODECS[preset.output];
    return { key: 'StepFormatCodecs', values: [output, s.enable_audio ? `${video}, ${audio}` : video] };
  }
  if (LOSSLESS.includes(preset.output)) return { key: 'StepFormatLossless', values: [output] };
  if (has(defaults, 'audio_bitrate')) return { key: 'StepFormatBitrate', values: [output, s.audio_bitrate] };
  if (has(defaults, 'image_quality')) return { key: 'StepFormatQuality', values: [output, s.image_quality] };
  return { key: 'StepFormatPlain', values: [output] };
}

/** Whether `output` makes video, so resize can fit within a height. */
export const isVideo = (output) => VIDEO_OUTPUTS.includes(output);

// The controls of each setting, with the C# app's labels and slider ranges.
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
const percent = (number) => `${Math.round(number * 100)}%`;
/**
 * `label` and `title` are text keys. A field is a `check`, a `text`, a select of `options(output)`
 * as [value, key] pairs, or a slider over `range(output, settings)` shown by `show`.
 * Scale steps start at the minimum: 0.025 lands on 1 (100%).
 */
export const FIELDS = {
  video_scale: { label: 'Scale', range: () => [0.075, 2], step: 0.025, show: percent },
  image_scale: { label: 'Scale', range: () => [0.075, 16], step: 0.025, show: percent },
  video_rotation: { label: 'Rotate', options: () => ROTATIONS },
  image_rotation: { label: 'Rotate', options: () => ROTATIONS },
  video_quality: { label: 'Quality', title: 'VideoEncodingQualityTooltip', range: (output) => [0, VIDEO_QUALITY_MAX[output] ?? 51] },
  video_encoding_speed: { label: 'EncodingSpeed', title: 'VideoEncodingSpeedTooltip', options: () => SPEEDS.map((speed) => [speed, `VideoEncodingSpeed${speed}Name`]) },
  video_frames_per_second: { label: 'FramesPerSecond', range: () => [1, 30] },
  image_quality: { label: 'Quality', range: () => [0, 100], step: 5 },
  image_clamp_size_power_of2: { label: 'ClampToLowestPowerOfTwoSize', check: true },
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
    show: (number) => `${number} kbps`,
  },
  enable_audio: { label: 'AudioTitle', check: true },
  audio_channel_count: { label: 'ChannelCountTitle', title: 'ChannelCountTooltip', options: () => [[0, 'SameChannelCountOption'], [1, 'MonoOption'], [2, 'StereoOption']] },
  ffmpeg_custom_command: { label: 'FFMPEGCustomArguments', title: 'FFMPEGCustomArgumentsTooltip', text: true },
};
const STEP_FIELDS = {
  resize: ['video_scale', 'image_scale'],
  rotate: ['video_rotation', 'image_rotation'],
  format: ['video_quality', 'video_encoding_speed', 'video_frames_per_second', 'image_quality', 'image_clamp_size_power_of2', 'audio_encoding_mode', 'audio_bitrate'],
  sound: ['enable_audio', 'audio_channel_count'],
  custom: ['ffmpeg_custom_command'],
};

/** The settings `step` edits for an output with these defaults, in the order the editor shows them. */
export const fieldsOf = (step, defaults) => (STEP_FIELDS[step] ?? []).filter((key) => has(defaults, key));

/** Gives `step` a first value that changes something, so it shows. */
export function addStep(step, preset, defaults) {
  const s = preset.settings;
  switch (step) {
    case 'resize':
      s[scaleKey(defaults)] = 0.5;
      break;
    case 'rotate':
      s[rotationKey(defaults)] = 90;
      break;
    case 'sound':
      if (has(defaults, 'enable_audio')) s.enable_audio = false;
      else s.audio_channel_count = 1;
      break;
    case 'fit':
      s.target_size = 25_000_000;
      break;
  }
}
