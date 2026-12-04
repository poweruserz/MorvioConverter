# Studio player: design

Date: 2026-12-04. Branch `rust-core`. Builds on the Studio design
(`2026-12-03-studio-ui-design.md`), whose non-goal "Playing video or audio" this reverses.

## Why

The user wants Morvio to be better than Bandicut and to take the best features of the paid cutters.
On 2026-12-04 they chose four projects, done in this order, each with its own design:

1. **This player.**
2. The cut tool: several parts kept or removed, split into files, and smart cut (only the frames around
   a cut are re-encoded, the rest copied, so a cut is exact and still takes seconds).
3. Joining files.
4. Output speed (0.1×–10×) and flipping.

A cutter needs a player: a cut point is found by watching, not by dragging over 40 thumbnails. Today
the stage shows only the frame under the playhead, and nothing plays.

## Goals

- Video and audio files play in the stage from the playhead. The playhead and the clock follow.
- Controls: play/pause, one frame back/forward, playback speed 0.25×–2× with the pitch kept, volume and
  mute.
- Every file plays. If the window's own player cannot play a file, Morvio makes a temporary 720p
  copy with ffmpeg and shows its progress while it waits.
- Paused, the stage shows the exact frame under the playhead.
- After a conversion, a made video plays too ("Result").

## Non-goals

- Playing only the kept parts, skipping the removed ones ("play the result"): project 2, with
  segments.
- Segments, split, smart cut, join, output speed, flip: projects 2–4.
- Subtitles, choosing between audio tracks, chapters.
- Playing backwards. J slows playback down; it does not rewind.
- Saving the volume, mute or speed between sessions.
- Playing a made file that is only sound (MP3 to Ogg, MP4 to MP3). The Result button appears, as
  today, only when the made file has a picture.

## Anti-goals

- The player opens only the files the window names. These are queue files, their made files and
  their preview copies. It gets no general access to the disk.
- No preview copy stays on disk after the app closes. Copies left by a crash are removed at the next
  start.
- Scrubbing stays as instant as today. Dragging the playhead must not wait for the video to seek.

## Constraints

- What the window's player (WebView2, Edge 158 on the user's PC) said it can play, per `canPlayType`:
  - **Video, yes:** MP4 with H.264, HEVC and AV1; WebM with VP9 and Opus; MKV with H.264.
  - **Audio, yes:** MP3, AAC, M4A, FLAC, WAV, Ogg Vorbis, Opus.
  - **No:** AVI, WMV, MPEG-TS, Ogg Theora, `video/quicktime`, WMA, AIFF, AC3.
  - **HEVC:** it depends on a Windows extension, so it differs from PC to PC. macOS and Linux webviews
    differ too.
- Tauri 2 shows local files in the window through the asset protocol. This needs:
  - the `protocol-asset` feature on the `tauri` dependency;
  - `app.security.assetProtocol.enable` in `tauri.conf.json`, with an empty scope;
  - each file allowed at run time with `asset_protocol_scope().allow_file(path)`;
  - `media-src 'self' asset: http://asset.localhost` added to the CSP.
- `tauri` stays where `Cargo.lock` has it (2.12.7). `tauri-plugin-mcp-bridge` 0.13 pins it.
- Every new string is needed in all 27 languages of `app/ui/strings.json` (`strings.test.mjs`
  enforces this).
- The facts already give `duration`, `fps`, `video_codec` and `audio_codec` (ffmpeg's codec names).

## Approaches

- **A. The window's own player (`<video>`, `<audio>`), plus an ffmpeg preview copy for what it
  cannot play.** Chosen. It is little code, sound stays in sync, and it uses hardware decoding.
- **B. ffmpeg decodes frames and sound, and the window draws them.** It would play everything without
  a copy, but keeping sound in sync is hard and it costs CPU on every frame. Rejected.
- **C. Embedding mpv.** It plays everything, but it adds a large native dependency on each OS and has
  to be drawn together with the webview. Rejected.

## Design

### The stage

```
┌──────────────────────── preview ────────────────────────┐
│                  the video plays here                   │
│        (a file that needs a copy:  ◌  preparing 42%)    │
└─────────────────────────────────────────────────────────┘
 ⏮  ▶  ⏭   00:12,40 / 00:28,48               1× ▾   🔊 ━━━○──
 ├ 00:00 ─────── 00:10 ─────── 00:20 ───────┤
 [ filmstrip · waveform · trim handles · ▼ playhead ]
```

- **What fills the preview:**
  - A video that can play: a `<video>` in the preview area.
  - An audio file: an `<audio>`, with the big waveform as today.
  - An image, a PDF, or a video waiting for its copy: the `<img>` as today. Once the copy is ready, it
    switches to the `<video>`.
- **The controls line** replaces today's clock line. From left to right:
  - ⏮ ▶/⏸ ⏭;
  - the clock;
  - a speed menu: 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2;
  - a mute button and a volume slider.

  Images and PDFs keep no controls line, as today.
- **Playing:**
  - It starts at the playhead.
  - At the end it stops, with the playhead at the end. ▶ there starts again from 0.
  - The playhead and the clock follow the playing time on every frame shown.
- **Paused:** the `<video>` shows the frame. A file the `<video>` shows makes no ffmpeg `preview`
  requests. The filmstrip and the waveform stay as today.
- **Dragging the playhead:** filmstrip frames stand in at once while the `<video>` seeks. On release,
  it shows the exact frame. If it was playing, it goes on playing after the release.
- **Keys:** they work while focus is in the stage column, but not in a text field or a select.

  | Key | Does |
  |---|---|
  | Space | Play or pause |
  | K | Pause |
  | J / L | One speed step down / up |
  | `,` / `.` | One frame back / forward (1/fps; 1/30 when fps is unknown) |
  | ← / → | 1 s (with Shift, 10 s), as today |
  | Home / End, I / O | As today |
- **Redraws:** playback goes on when the stage is redrawn for the same file, for example when
  Convert is pressed, a conversion ends, or files are added.
- **Leaving a file:** choosing another file, or removing this one, pauses it and lets go of the
  element.
- **Session settings:** volume, mute and speed carry over from file to file during the session.
- **Original and Result:**
  - The button pair appears as today, when the made file has a picture.
  - Result shows the made file from its start, as `shownPicture` does today. Its ▶ plays the made
    file, natively or from its own copy.
  - While Result is shown, the clock gives the made file's own time and length. The made file can be
    shorter than the source (a trim) or of another speed (the Tempo recipes). The timeline belongs to
    the source, so its playhead stays where it was.
  - Moving the playhead on the timeline goes back to Original, as today.

### Playing natively, or from a copy

- **The window decides.** A file plays natively when both are true:
  - its container and codecs are in the table below;
  - `canPlayType` answers "probably" or "maybe" for its type and codec.

  Otherwise it plays from a copy. If native playback still fails (the media `error` event), it falls
  back to a copy, once.
- **The table:**
  - **Video:** `h264`, `hevc`, `av1`, `vp8`, `vp9` in `mp4`, `m4v`, `mov`, `mkv`, `webm`.
  - **Audio:** `aac`, `mp3`, `opus`, `vorbis`, `flac`, `pcm_*` in `mp3`, `m4a`, `aac`, `flac`, `wav`,
    `ogg`, `opus`, `webm`, `mkv`, `mp4`, `m4v`, `mov`.
  - **A video with an audio codec outside the list** (an MP4 with AC3, for example) uses a copy.
    Otherwise it would play without sound.
  - **MOV with H.264** is tried natively, even though `video/quicktime` says no. Such files are MP4
    inside.
- **The copy:**
  - It is made when ▶ is first pressed for the file, not in advance.
  - Format: MP4, H.264 with `-preset ultrafast` and CRF about 28, at most 720 pixels tall; AAC 128k
    stereo; `-movflags +faststart`. An audio-only file becomes AAC in M4A.
  - The copy is not a recipe: the recipe settings cannot ask for faststart, a fixed AAC or M4A. It is
    its own ffmpeg call, with progress and cancel like a conversion.
  - It runs outside the conversion queue. It gets no queue row, no History entry, and does not count
    for "exit when done". It does not wait behind a batch of conversions.
  - While it is made, the stage shows the spinner with "Preparing playback 42%" over the frame, and
    playing starts when it is done.
- **Copy lifetime:**
  - One copy per file version (path and modified time), kept for the session.
  - Removing the file from the queue cancels its copy and deletes it.
  - Copies live in a `previews` folder under the app's cache folder. The folder is deleted on exit
    (`RunEvent::Exit`) and at start.

### Security

- The asset scope starts empty. A new command allows exactly one file when the window is about to play
  it. The window already names any path to `facts` and `preview`, which read it with ffmpeg, so this
  does not widen what the window can read.
- The command allows only an existing regular file, never a folder.
- Files are never forbidden again (`forbid_file`): Tauri would then refuse to allow them later.
- The CSP gains `media-src` for the asset protocol only.

### Strings

New strings, in all 27 languages:

- `Play`, `Pause`, `PreviousFrame`, `NextFrame`
- `PlaybackSpeed`, `Volume`, `Mute`, `Unmute`
- `PreparingPlayback` ("Preparing playback {0}%")
- `PlaybackFailed`: when even the copy cannot be made

## Testing

- **Pure logic, in a module with Node tests:**
  - native or copy, from the facts and a `canPlayType` stand-in;
  - J/L speed steps and their limits;
  - the time of one frame step;
  - ▶ at the end starting from 0.
- **Rust:**
  - the copy's ffmpeg arguments;
  - the `previews` folder emptied at start and at exit;
  - the allow command refusing folders and missing paths.
- **Live, on the user's PC through the MCP bridge:**
  - the 28 s 4K MP4 plays, and the playhead and clock follow it;
  - an AVI plays after its copy, with the progress shown;
  - an MP3 plays over its waveform;
  - Space, J, K, L, `,` and `.` work;
  - scrubbing stays instant;
  - Result plays the made file;
  - no copy remains after the app closes.

## Decided by the user

- Approach A.
- The four projects and their order.
- The controls, the speed range, the keys and the copy, as shown in the conversation on 2026-12-04.
- "Play the result" waits for project 2.

## My calls (not asked)

- Result shows the made file from its start with its own clock. The timeline stays the source's. This
  was settled after the builder check.
- Made files that are only sound get no Result playback in this project. This was settled after the
  builder check.

- ▶ at the end starts again from 0.
- J slows down and does not rewind.
- Volume, mute and speed last for the session only.
- The copy is made on the first ▶, not in advance. There is one per file version. Removing the file
  cancels it.
- MOV with supported codecs is tried natively.
- `PlaybackFailed` shows when even the copy fails.

## Left to the builder

- The markup and icons of the controls. The sprite in `index.html` has no play or pause icon yet.
- Whether to use `requestVideoFrameCallback` or `requestAnimationFrame` to follow the playing time.
- How the filmstrip stand-in sits over the `<video>` during a drag.
- The copy's exact ffmpeg settings, within the bounds above.
