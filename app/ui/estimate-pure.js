// What a conversion will make, worked out from the file's facts and its recipe: the Result column.
// No DOM here, so the tests can run it.

/** Numbers each request so that only the answer to the newest one is used. */
export function makeLatest() {
  let newest = 0;
  return { next: () => ++newest, isCurrent: (number) => number === newest };
}

/** "1280 × 720", kept left to right so a right-to-left page does not show it as 720 × 1280. */
export const pictureText = (width, height) => (width ? `⁦${width} × ${height}⁩` : '—');

/**
 * Sends only the newest of requests made within `delay` ms of each other: `ask(number)`, then
 * `use(answer)` unless another request came meanwhile, even one still waiting to be sent. Called
 * with nothing, it only drops what is pending.
 */
export function latestAfter(delay) {
  const latest = makeLatest();
  let timer = 0;
  return (ask, use) => {
    const number = latest.next();
    clearTimeout(timer);
    if (!ask) return;
    timer = setTimeout(async () => {
      const answer = await ask(number);
      if (latest.isCurrent(number)) use(answer);
    }, delay);
  };
}

// ffmpeg's codec names as people know them; others are shown in capitals.
const CODECS = { aac: 'AAC', mp3: 'MP3', mp3float: 'MP3', opus: 'Opus', vorbis: 'Vorbis', flac: 'FLAC', alac: 'ALAC', ac3: 'AC-3', eac3: 'E-AC-3', wmav2: 'WMA' };
export const codecName = (codec) => (codec.startsWith('pcm_') ? 'PCM' : (CODECS[codec] ?? codec.toUpperCase()));

const AUDIO_OUTPUTS = ['aac', 'flac', 'mp3', 'ogg', 'wav'];
const IMAGE_OUTPUTS = ['avif', 'ico', 'jpg', 'pdf', 'png', 'webp'];
const H264_OUTPUTS = ['mkv', 'mp4'];
// The sound codec each format writes; formats missing here keep no sound.
const SOUND_OF = { aac: 'AAC', avi: 'MP3', flac: 'FLAC', mkv: 'AAC', mp3: 'MP3', mp4: 'AAC', ogg: 'Vorbis', ogv: 'Vorbis', wav: 'PCM', webm: 'Vorbis' };

const even = (n) => Math.max(2, Math.round(n / 2) * 2);
const quarterTurn = (degrees) => [90, 270].includes(Math.round(((degrees % 360) + 360) % 360));

/** The picture size, mirroring the core: images scale, turn, then fit their long side; videos scale or fit a height, then turn. */
function picture({ width, height }, s, output) {
  let w = width;
  let h = height;
  if (IMAGE_OUTPUTS.includes(output)) {
    const scale = s.image_scale > 0 ? s.image_scale : 1;
    w = Math.max(1, Math.round(w * scale));
    h = Math.max(1, Math.round(h * scale));
    if (quarterTurn(s.image_rotation ?? 0)) [w, h] = [h, w];
    const max = s.image_maximum_size ?? 0;
    if (max > 0 && Math.max(w, h) > max) {
      const ratio = max / Math.max(w, h);
      w = Math.round(w * ratio);
      h = Math.round(h * ratio);
    }
    return { width: w, height: h };
  }
  if (s.video_max_height > 0) {
    const fitted = Math.floor(Math.min(h, s.video_max_height) / 2) * 2;
    w = even((w * fitted) / h);
    h = fitted;
  } else {
    const scale = s.video_scale > 0 ? s.video_scale : 1;
    // H.264 rounds down to even sides, as the core's filter does.
    const side = H264_OUTPUTS.includes(output) ? (n) => Math.trunc((n * scale) / 2) * 2 : (n) => Math.round(n * scale);
    w = side(w);
    h = side(h);
  }
  if (quarterTurn(s.video_rotation ?? 0)) [w, h] = [h, w];
  return { width: w, height: h };
}

/**
 * What converting a file with `facts` by `recipe`, cut to `trim`, will make:
 * `{width, height, duration, sound: {codec, channels} | null}`, null where there is none.
 */
export function resultOf(facts, recipe, trim) {
  const s = recipe.settings;
  const output = recipe.output;
  // A custom command's arguments are anyone's guess.
  if (s.enable_ffmpeg_custom_command) return { width: null, height: null, duration: null, sound: null };
  const result = { width: null, height: null, duration: trim ? trim.length : (facts.duration ?? null), sound: null };
  if (IMAGE_OUTPUTS.includes(output)) result.duration = null;
  if (facts.width && facts.height && !AUDIO_OUTPUTS.includes(output)) Object.assign(result, picture(facts, s, output));
  const keepsSound = SOUND_OF[output] && (AUDIO_OUTPUTS.includes(output) || s.enable_audio !== false);
  if (facts.audio_codec && keepsSound) {
    const channels = AUDIO_OUTPUTS.includes(output) && s.audio_channel_count > 0 ? s.audio_channel_count : (facts.audio_channels ?? null);
    result.sound = { codec: SOUND_OF[output], channels };
  }
  return result;
}

/** What a made file is, read from its `facts`, in the shape `resultOf` gives. */
export const madeResult = (facts) => ({
  width: facts.width ?? null,
  height: facts.height ?? null,
  duration: facts.duration ?? null,
  sound: facts.audio_codec ? { codec: codecName(facts.audio_codec), channels: facts.audio_channels ?? null } : null,
});
