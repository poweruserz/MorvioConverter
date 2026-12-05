// The player's decisions, kept apart from the page so they can be tested.

export const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2];

// What the window asks its player about each video codec it might play.
const VIDEO_TYPES = {
  h264: 'video/mp4; codecs="avc1.640028"',
  hevc: 'video/mp4; codecs="hvc1.1.6.L120.90"',
  av1: 'video/mp4; codecs="av01.0.08M.08"',
  vp8: 'video/webm; codecs="vp8"',
  vp9: 'video/webm; codecs="vp9"',
};
const VIDEO_CONTAINERS = ['mp4', 'm4v', 'mov', 'mkv', 'webm'];
const SOUND_CONTAINERS = ['mp3', 'm4a', 'aac', 'flac', 'wav', 'ogg', 'opus', 'webm', 'mkv', 'mp4', 'm4v', 'mov'];
const SOUND_CODECS = ['aac', 'mp3', 'opus', 'vorbis', 'flac'];

const soundPlays = (codec) => SOUND_CODECS.includes(codec) || codec.startsWith('pcm_');

// Whether the window's own player can play the file; otherwise it needs a copy. `canPlay` is
// `canPlayType` of a media element.
export function playsNatively(ext, facts, canPlay) {
  const container = ext.toLowerCase();
  const { video_codec: video, audio_codec: sound } = facts;
  if (video) {
    const type = VIDEO_TYPES[video];
    return VIDEO_CONTAINERS.includes(container) && !!type && canPlay(type) !== '' && (!sound || soundPlays(sound));
  }
  return !!sound && SOUND_CONTAINERS.includes(container) && soundPlays(sound);
}

// The next speed up (`step` 1) or down (-1), staying at the ends.
export function nextSpeed(speed, step) {
  const index = SPEEDS.indexOf(speed) + step;
  return SPEEDS[Math.min(Math.max(index, 0), SPEEDS.length - 1)] ?? 1;
}

// One frame on (`step` 1) or back (-1); 30 frames a second when the rate is unknown.
export function frameStep(at, fps, step, duration) {
  return Math.min(Math.max(at + step / (fps > 0 ? fps : 30), 0), duration);
}

// Play at the end starts again from the start.
export const playFrom = (at, duration) => (at >= duration - 0.01 ? 0 : at);

/** Whether a key pressed in `target` is the control's own: Space presses a button, a field types every key. */
export function ownsKey(target, key) {
  const { tagName, type } = target;
  if (tagName === 'BUTTON') return key === ' ';
  if (tagName === 'INPUT') return type !== 'range';
  return tagName === 'SELECT' || tagName === 'TEXTAREA';
}
