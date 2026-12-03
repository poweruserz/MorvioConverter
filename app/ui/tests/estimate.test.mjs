import assert from 'node:assert/strict';
import { test } from 'node:test';

import { latestAfter, madeResult, makeLatest, pictureText, resultOf } from '../estimate-pure.js';

test('only the newest estimate is current', () => {
  const l = makeLatest();
  const a = l.next();
  const b = l.next();
  assert.equal(l.isCurrent(a), false);
  assert.equal(l.isCurrent(b), true);
});

const video = { duration: 40, width: 1280, height: 720, video_codec: 'h264', audio_codec: 'aac', audio_channels: 2 };
const mp4 = (settings) => ({ output: 'mp4', settings: { video_scale: 1, video_rotation: 0, enable_audio: true, ...settings } });

test('an untouched video keeps its picture, length and sound', () =>
  assert.deepEqual(resultOf(video, mp4({}), null), { width: 1280, height: 720, duration: 40, sound: { codec: 'AAC', channels: 2 } }));

test('a trim shortens the result', () => assert.equal(resultOf(video, mp4({}), { start: 5, length: 10 }).duration, 10));

test('half the scale halves the picture', () => assert.deepEqual([resultOf(video, mp4({ video_scale: 0.5 }), null).width, resultOf(video, mp4({ video_scale: 0.5 }), null).height], [640, 360]));

test('fitting within a height keeps the aspect and even sides', () => {
  const { width, height } = resultOf(video, mp4({ video_max_height: 480 }), null);
  assert.deepEqual([width, height], [854, 480]);
});

test('a quarter turn swaps the sides', () => {
  const { width, height } = resultOf(video, mp4({ video_rotation: 90 }), null);
  assert.deepEqual([width, height], [720, 1280]);
});

test('removing the sound leaves none', () => assert.equal(resultOf(video, mp4({ enable_audio: false }), null).sound, null));

test('a song made mono has one channel', () =>
  assert.deepEqual(resultOf({ duration: 3, audio_codec: 'flac', audio_channels: 2 }, { output: 'mp3', settings: { audio_channel_count: 1 } }, null).sound, { codec: 'MP3', channels: 1 }));

test('an image at most 800 pixels on its long side', () => {
  const photo = { width: 4000, height: 3000 };
  const { width, height } = resultOf(photo, { output: 'jpg', settings: { image_scale: 1, image_maximum_size: 800, image_rotation: 0 } }, null);
  assert.deepEqual([width, height], [800, 600]);
});

test('a video made into sound has no picture', () => assert.equal(resultOf(video, { output: 'mp3', settings: { audio_channel_count: 0 } }, null).width, null));

test('a picture size reads width first in right-to-left languages too', () => assert.equal(pictureText(1280, 720), '⁦1280 × 720⁩'));

test('no picture is a dash', () => assert.equal(pictureText(null, null), '—'));

test('an answer is dropped once a newer request is made, even before that one is sent', async () => {
  const later = latestAfter(0);
  const shown = [];
  let release;
  later(() => new Promise((resolve) => (release = resolve)), (answer) => shown.push(answer));
  await new Promise((resolve) => setTimeout(resolve, 10));
  later(async () => 'new', (answer) => shown.push(answer));
  release('old');
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.deepEqual(shown, ['new']);
});

test('a custom command makes what nobody can tell', () =>
  assert.deepEqual(resultOf(video, mp4({ enable_ffmpeg_custom_command: true }), null), { width: null, height: null, duration: null, sound: null }));

test('a made file is what it is, not what the recipe predicts', () =>
  assert.deepEqual(madeResult({ width: 640, height: 360, duration: 4.97, audio_codec: 'aac', audio_channels: 2 }), {
    width: 640,
    height: 360,
    duration: 4.97,
    sound: { codec: 'AAC', channels: 2 },
  }));

test('a made image has no length and no sound', () =>
  assert.deepEqual(madeResult({ width: 800, height: 600 }), { width: 800, height: 600, duration: null, sound: null }));
