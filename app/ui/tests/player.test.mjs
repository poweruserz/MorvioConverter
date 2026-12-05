import assert from 'node:assert/strict';
import { test } from 'node:test';

import { frameStep, nextSpeed, ownsKey, playFrom, playsNatively } from '../player-pure.js';

const yes = () => 'probably';
const no = () => '';

test('an H.264 MP4 plays natively', () =>
  assert.equal(playsNatively('mp4', { video_codec: 'h264', audio_codec: 'aac' }, yes), true));

test('an AVI needs a copy', () =>
  assert.equal(playsNatively('avi', { video_codec: 'mpeg4', audio_codec: 'mp3' }, yes), false));

test('an MP4 with AC3 sound needs a copy', () =>
  assert.equal(playsNatively('mp4', { video_codec: 'h264', audio_codec: 'ac3' }, yes), false));

test('HEVC plays natively only where the window can', () => {
  const hevc = { video_codec: 'hevc', audio_codec: 'aac' };
  assert.equal(playsNatively('mp4', hevc, yes), true);
  assert.equal(playsNatively('mp4', hevc, no), false);
});

test('a MOV with H.264 is tried natively', () =>
  assert.equal(playsNatively('mov', { video_codec: 'h264', audio_codec: 'aac' }, yes), true));

test('an MP3 plays natively; a WMA needs a copy', () => {
  assert.equal(playsNatively('mp3', { audio_codec: 'mp3' }, yes), true);
  assert.equal(playsNatively('wma', { audio_codec: 'wmav2' }, yes), false);
});

test('a WAV with any PCM plays natively', () =>
  assert.equal(playsNatively('wav', { audio_codec: 'pcm_s24le' }, yes), true));

test('J and L step through the speeds and stop at the ends', () => {
  assert.equal(nextSpeed(1, 1), 1.25);
  assert.equal(nextSpeed(2, 1), 2);
  assert.equal(nextSpeed(0.25, -1), 0.25);
});

test('a_frame_step_is_one_frame_inside_the_file', () => {
  assert.equal(frameStep(1, 25, 1, 10), 1.04);
  assert.ok(Math.abs(frameStep(1, null, -1, 10) - (1 - 1 / 30)) < 1e-9);
  assert.equal(frameStep(0, 25, -1, 10), 0);
  assert.equal(frameStep(10, 25, 1, 10), 10);
});

test('play from the end starts again from 0', () => {
  assert.equal(playFrom(10, 10), 0);
  assert.equal(playFrom(4, 10), 4);
});

test('keys_in_form_controls_are_left_to_them', () => {
  assert.equal(ownsKey({ tagName: 'BUTTON' }, ' '), true, 'Space presses a button');
  assert.equal(ownsKey({ tagName: 'SELECT' }, 'k'), true);
  assert.equal(ownsKey({ tagName: 'TEXTAREA' }, 'j'), true);
  assert.equal(ownsKey({ tagName: 'INPUT', type: 'text' }, 'l'), true);
  assert.equal(ownsKey({ tagName: 'DIV' }, ' '), false);
});

test('the player keys work after a button or the volume is clicked', () => {
  for (const key of ['k', 'j', 'l', ',', '.']) assert.equal(ownsKey({ tagName: 'BUTTON' }, key), false, key);
  assert.equal(ownsKey({ tagName: 'INPUT', type: 'range' }, 'l'), false);
});
