# Morvio Studio: the app window redesign

Date: 2026-12-03. Branch: `rust-core`. Mockup: `assets/2026-12-03-studio-mock.png` (source `assets/2026-12-03-studio-mock.html`).

## Intent

The first Tauri window (commit 3f0b7ea) works, but the user found it generic: a dark sidebar, a blue
button, pill badges and a list of identical rows, which any template has. They asked for a radical,
detailed interface that is not limited to what File Converter can do. Of three mocked directions
(below) they picked "Studio": a dark media tool with a preview, a timeline with trimming, a
before/after comparison and "recipes" in place of presets.

The right-click menu stays the fast path: one click, no window. The window is for files that need a
look first: check the preview, trim, fit a size, see what the result will be.

## Goals

1. One window, three columns: **Queue** (files) on the left, **Stage** (the selected file) in the
   middle, **Recipe** (what will be done to it) on the right. The mockup is the visual spec.
2. Every file shows what it is: a video gets frames and a filmstrip, audio a waveform, an image a
   thumbnail, a PDF its first page. The Stage shows the file's facts (resolution, duration, frame
   rate, codecs, pages, size).
3. **Trim** videos and audio on the timeline: drag the in and out handles, or type the times.
4. **Recipe**: the preset shown as the steps it applies, in the order they run: Resize, Rotate,
   Format, Sound, Fit to size, Save to. Steps the preset does not use are offered under
   "Add step".
5. **Fit to size** (new): "at most 25 MB" makes the video or audio fit that size.
6. **Before and after**: a table of the original's facts next to the predicted result's (changed
   values in the accent colour), with the estimated output size; after converting, the real values,
   and an Original/Result toggle on the preview.
7. **History** (new): finished conversions, kept between runs, with Open, Show in folder and Remove.
8. Settings, the recipe list and the history use the same visual language.

## Non-goals

- Playing video or audio. The preview shows the frame under the playhead (scrubbing), nothing plays.
- Editing beyond trimming: no cropping a region, no joining files, no multiple tracks.
- Reordering recipe steps: the order is the pipeline's order (trim, resize, rotate, encode).
- A light theme.
- Fit to size for images and PDFs.

## Anti-goals (a failure even if it works)

- Looking like a template again: no gradients, no row of identical cards, no decoration that carries
  no information.
- Hiding the simple path: dropping a file and pressing Convert must work without opening a step.
- Changing ffmpeg arguments for existing presets: `tests/golden` compares them with the C# app line
  by line, and those comparisons must keep passing unchanged.
- Breaking the right-click launch (`morvio-app --preset NAME FILE...`) or the C# settings import.

## Constraints

- Tauri 2.12 (the MCP bridge pins it); vanilla ES modules, no npm; offline (fonts ship with the app,
  no CDN); the CSP allows `img-src 'self' data:`, so previews travel as data URLs.
- Presets stay in the existing TOML; recipes are a view of presets plus new optional fields, so the
  right-click menus, the C# import and `tests/golden` keep working.
- Windows, macOS and Linux CI must stay green; fmt, clippy `-D warnings` and tests pass.
- Every new string is translated into the 27 cultures in `app/ui/strings.json`, English as fallback.

## Approaches considered

| | Idea | Trade-off |
|---|---|---|
| A, Format wall | The screen is the output formats as big colour tiles; drop a file on "MP3" to make it MP3. | The easiest to grasp and the most unusual, but little room for detail. |
| B, Bench | A light, tactile device: cartridges of files, a preview with trimming, an estimated-size readout, quality and size controls. | Detailed and still simple; a familiar layout. |
| **C, Studio (picked)** | A dark media tool: queue, stage with timeline, recipe of steps. | The most detail and the most new features; presets become recipes, so the presets editor changes the most. |

The user picked C.

## Decisions

### Look

- Palette: background `#19181D`, panel `#212026`, raised `#2B2A31`, line `#36343D`, text `#EEECF2`,
  muted `#9A97A6`, accent amber `#FFB547` (selection, trim range, current step, primary button).
  Amber is the only accent; colour otherwise comes from the previews themselves. Audio waveforms
  are green `#5FD39B` on `#15241D`. Success `#3BB273`; errors use a red to be picked with the
  palette.
- Type: Schibsted Grotesk (OFL), shipped as woff2 under `app/ui/fonts/`, weights 400 to 800 from the
  variable font. Timecodes use proportional figures (the tabular ones space the comma and colon
  wide).
- Corners: 8 px on panels and steps, 5 to 6 px on controls, 4 px on thumbnails.
- Dark only. Motion only answers an action (a step opening, a row finishing); `prefers-reduced-motion`
  removes it.
- RTL languages mirror the columns; the timeline always runs left to right, as time does.

### Queue (left column)

- Groups: "Waiting", "Converting", "Done", "Failed", each with a count; a file moves between them.
- Each row: thumbnail (52 x 34), name, one line of facts (size, duration or pages). Converting rows
  show a progress bar and percent; done rows show size before and after; failed rows show the reason.
- Click selects (Stage and Recipe follow); Ctrl/Shift+click selects several, and the Recipe then
  edits all of them. Delete removes waiting files. A drop zone at the bottom, plus "+ Add" (Ctrl+O).
- Files no recipe accepts stay in the list with "No recipe converts .ext files" and are skipped.

### Stage (middle column)

- Title (the file name) and, once converted, an Original/Result toggle.
- Preview: the frame under the playhead (video), the image, the first PDF page, or for audio the
  waveform drawn large.
- Timeline (video and audio): a ruler, a filmstrip (video), a waveform (both), the trim range with
  amber handles, a playhead. Dragging the playhead scrubs through the extracted frames. Keys: I and O
  set the in and out points at the playhead, the arrow keys move it, Home and End jump.
- Timecode of the playhead and the total, e.g. `01:08,40 / 03:42,00`.
- Comparison table, Original next to Result: resolution, duration, size, and pages for PDFs.

### Recipe (right column)

- A recipe picker at the top (the presets that accept the selected file), then the steps:

  | Step | Preset fields it shows | New? |
  |---|---|---|
  | Resize | `video_scale`, `image_scale`, `image_maximum_size`, `video_max_height` | `video_max_height` |
  | Rotate | `video_rotation`, `image_rotation` | |
  | Format | `output`, quality, bitrate, encoding mode and speed, frame rate | |
  | Sound | `enable_audio`, `audio_channel_count` | |
  | Fit to size | `target_size` in bytes, optional | yes |
  | Save to | `template` | |

  "Afterwards" (`post_action`) is not offered: the core refuses every value but "none" today, and
  porting it means deleting or moving the user's originals, which is its own piece of work.

  Each step is one row that opens in place; the row's summary is written in plain words
  ("1920 x 1080, aspect kept"). A step whose value is the default is not shown; "+ Add step" lists the
  missing ones.
- Trim is per file, not part of the recipe; it shows as a "This file" line above the steps when set.
- Editing a step changes only this conversion. "Save recipe" writes it back (or as a new recipe) with
  the existing save path; the Recipes view (the old Presets view) lists and manages them.
- Below the steps: Save to, the estimated output size, Convert ("Apply to 4 files") and Save recipe.

### Core work (morvio-core and the Tauri commands)

- **Media facts**: parse `ffmpeg -i` (the project ships no ffprobe) for duration, resolution, frame
  rate, codecs; image size from the image decoder; page count from pdfium.
- **Previews**: video frames with ffmpeg (about 40 per file, 160 px wide JPEG), the audio waveform as
  peak values (about 1000), image thumbnails with the image crate, the first PDF page with pdfium.
  Made on demand when a file is added, cached per file path and modification time in the private
  temp directory, returned as data URLs or numbers.
- **Trim**: start and end on the task (not the preset); `-ss` before the input and `-to` after, only
  when set, so golden arguments do not change.
- **Fit to size**: video bitrate = target bits / duration minus the audio bitrate, encoded in two
  passes; audio picks the bitrate that fits. Only when `target_size` is set.
- **Estimated size**: audio from bitrate x duration, fit to size from the target, images by encoding
  in memory, video by encoding three 2-second samples with the chosen settings and extrapolating.
  Only for the selected file, debounced, cancelled when the selection or recipe changes. Shown with
  "≈".
- **History**: finished jobs appended to `history.json` next to `settings.toml` (input, output,
  sizes, recipe name, finish time), the newest 500 kept.

## Settled after the builder check

These were open after the first draft; each is the author's call, for the user to check.

1. **Recipe per file.** Each file keeps its own recipe and its own edits, as each row's preset does
   today. A new file gets the recipe last used for its type. Selecting several files edits them
   together; the picker then lists the recipes that accept all of them, and if there is none it says
   so and asks to select fewer. Convert converts every waiting file with its own recipe; the button
   reads "Convert, 4 files".
2. **Fit to size is a hard limit.** Two passes with x264 in software, whatever the hardware setting
   (the GPU encoders have no two-pass mode), aiming 3% under the target. If the result is still over,
   one more encode at a bitrate scaled by target/actual; if that is over too, the job fails with the
   sizes. Before starting, a target that cannot be met (the audio alone is larger, or the video
   bitrate would fall under 150 kb/s) is refused with the reason and what would help (a lower audio
   bitrate, a shorter trim, a smaller size). VBR audio presets switch to a fixed bitrate when a target
   is set. The step is not offered for GIF, WAV, FLAC, images or PDFs.
3. **Afterwards stays out** (see the table above).
4. **Recipes view**: the recipe list on the left, the same step editor as the Recipe column in the
   middle, and a "Details" section under it: name, folder, accepted input types, and the advanced
   fields no step shows (custom ffmpeg command and its switch, `enable_video`,
   `image_clamp_size_power_of2`). A recipe with a custom ffmpeg command shows that command as its only
   step in the Recipe column, and Trim and Fit to size are not offered for it.
5. **Resize** offers both a percentage (the existing scale fields) and "fit within" a height of 2160,
   1440, 1080, 720 or 480 lines, a new optional `video_max_height` (images keep
   `image_maximum_size`). The new field adds arguments only when set, so golden tests do not change.
6. **Right-click launches** open the Studio as today, with the files under "Converting". A queue
   thumbnail (one frame or a small image) is made when a file is added; the filmstrip, waveform and
   size estimate only when a file is selected.
7. Trim is written as `-ss START` before the input and `-t LENGTH` after it (with `-ss` before the
   input, `-to` would count from the cut point).

## Left to the builder

- How the UI modules split (today: app, convert, presets, options, store, i18n, dom, formats).
- IPC shapes, the cache layout and file names, frame and peak counts within the ranges above.
- The exact estimate sampling, the debounce, and how a cancelled estimate is stopped.
- How the work is split into commits; a sensible order is the look and layout on today's features
  first, then previews and facts, trim, fit to size and estimates, history.
