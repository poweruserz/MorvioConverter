import assert from 'node:assert/strict';
import { test } from 'node:test';

import { addable, addStep, applies, clearStep, fieldsOf, stepsOf, summary } from '../steps.js';

const CUSTOM = { enable_ffmpeg_custom_command: false, ffmpeg_custom_command: '' };
const MP4 = { enable_audio: true, video_quality: 28, video_encoding_speed: 'Medium', video_scale: 1, video_rotation: 0, audio_bitrate: 128, ...CUSTOM };
const WAV = { audio_encoding_mode: 'Wav16', audio_channel_count: 0, ...CUSTOM };
const JPG = { image_quality: 90, image_scale: 1, image_rotation: 0, image_maximum_size: 0, image_clamp_size_power_of2: false, ...CUSTOM };
const mp4 = { name: 'To Mp4', output: 'mp4', inputs: ['mov'], template: '(p)(f)', settings: { ...MP4 } };
const withSettings = (preset, settings) => ({ ...preset, settings: { ...preset.settings, ...settings } });

test('a plain mp4 recipe shows format and save to', () => assert.deepEqual(stepsOf(mp4, MP4), ['format', 'save']));
test('a scaled recipe shows resize first', () => assert.deepEqual(stepsOf(withSettings(mp4, { video_scale: 0.5 }), MP4), ['resize', 'format', 'save']));
test('a recipe without sound shows the sound step', () =>
  assert.deepEqual(stepsOf(withSettings(mp4, { enable_audio: false }), MP4), ['format', 'sound', 'save']));
test('a target size shows the fit step', () => assert.deepEqual(stepsOf(withSettings(mp4, { target_size: 25e6 }), MP4), ['format', 'fit', 'save']));
test('a custom command is the only step', () => assert.deepEqual(stepsOf(withSettings(mp4, { enable_ffmpeg_custom_command: true }), MP4), ['custom']));

test('fit to size is offered for mp4', () => assert.equal(applies('fit', mp4, MP4), true));
test('fit to size is not offered for wav', () => assert.equal(applies('fit', { ...mp4, output: 'wav', settings: { ...WAV } }, WAV), false));
test('resize is not offered for audio', () => assert.equal(applies('resize', { ...mp4, output: 'wav', settings: { ...WAV } }, WAV), false));
test('sound is not offered for images', () => assert.equal(applies('sound', { ...mp4, output: 'jpg', settings: { ...JPG } }, JPG), false));
test('a plain mp4 can add resize, rotate, sound and fit', () => assert.deepEqual(addable(mp4, MP4), ['resize', 'rotate', 'sound', 'fit']));

test('removing resize resets scale and drops max height', () => {
  const preset = structuredClone(withSettings(mp4, { video_scale: 0.5, video_max_height: 720 }));
  clearStep('resize', preset, MP4);
  assert.equal(preset.settings.video_scale, 1);
  assert.equal('video_max_height' in preset.settings, false);
});
test('removing fit drops the target', () => {
  const preset = structuredClone(withSettings(mp4, { target_size: 25e6 }));
  clearStep('fit', preset, MP4);
  assert.equal('target_size' in preset.settings, false);
});

test('half scale reads as 50 percent', () => assert.deepEqual(summary('resize', withSettings(mp4, { video_scale: 0.5 }), MP4), { key: 'ResizePercent', values: [50] }));
test('a height limit reads as fit within', () =>
  assert.deepEqual(summary('resize', withSettings(mp4, { video_max_height: 1080 }), MP4), { key: 'ResizeFitHeight', values: [1080] }));
test('the default template reads as next to the original', () => assert.deepEqual(summary('save', mp4, MP4), { key: 'SaveNextToOriginal', values: [] }));
test('a removed sound reads as removed', () => assert.deepEqual(summary('sound', withSettings(mp4, { enable_audio: false }), MP4), { key: 'SoundRemoved', values: [] }));
// Items, not one text: each keeps its own direction in a right-to-left language.
test('an mp4 lists its format and codecs', () => assert.deepEqual(summary('format', mp4, MP4), { list: ['MP4', 'H.264', 'AAC'] }));
test('an mp4 without sound lists no sound codec', () => assert.deepEqual(summary('format', withSettings(mp4, { enable_audio: false }), MP4), { list: ['MP4', 'H.264'] }));

// Presets arrive with every setting, the unused ones at 0 or false.
const UNUSED = { enable_audio: false, audio_bitrate: 0, audio_channel_count: 0, video_scale: 0, image_scale: 0, image_quality: 0 };
const full = (output, settings) => ({ name: 'x', output, inputs: [], template: '(p)(f)', settings: { ...UNUSED, ...settings } });
test('a mono wav reads as mono, not as sound removed', () =>
  assert.deepEqual(summary('sound', full('wav', { ...WAV, audio_channel_count: 1 }), WAV), { key: 'MonoOption', values: [] }));
test('a jpg reads its image scale', () => assert.deepEqual(summary('resize', full('jpg', { ...JPG, image_scale: 0.5 }), JPG), { key: 'ResizePercent', values: [50] }));
test('a jpg names its quality, not a bitrate', () => assert.deepEqual(summary('format', full('jpg', JPG), JPG), { key: 'StepFormatQuality', values: ['JPG', 90] }));
test('a wav with every setting shows only format and save', () => assert.deepEqual(stepsOf(full('wav', WAV), WAV), ['format', 'save']));

test('adding resize starts at half size', () => {
  const preset = structuredClone(mp4);
  addStep('resize', preset, MP4);
  assert.equal(preset.settings.video_scale, 0.5);
});
test('adding rotate turns a quarter', () => {
  const preset = structuredClone(mp4);
  addStep('rotate', preset, MP4);
  assert.equal(preset.settings.video_rotation, 90);
});
test('adding sound to a video removes it', () => {
  const preset = structuredClone(mp4);
  addStep('sound', preset, MP4);
  assert.equal(preset.settings.enable_audio, false);
});
test('adding sound to a wav makes it mono', () => {
  const preset = full('wav', WAV);
  addStep('sound', preset, WAV);
  assert.equal(preset.settings.audio_channel_count, 1);
});
test('the format step of an mp4 edits quality, speed and bitrate', () =>
  assert.deepEqual(fieldsOf('format', MP4), ['video_quality', 'video_encoding_speed', 'audio_bitrate']));
test('the resize step of a jpg edits the image scale', () => assert.deepEqual(fieldsOf('resize', JPG), ['image_scale']));

test('adding fit to size starts at 25 MB', () => {
  const preset = structuredClone(mp4);
  addStep('fit', preset, MP4);
  assert.equal(preset.settings.target_size, 25_000_000);
  assert.equal(applies('fit', preset, MP4), true);
});
