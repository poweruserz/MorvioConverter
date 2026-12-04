# Studio Player Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Video and audio files play in the Studio's stage, with play/pause, frame steps, speed,
volume and keys. Files the window cannot play get a temporary 720p ffmpeg copy.

**Architecture:**
- **Playing natively:** the window's own `<video>`/`<audio>` reads queue files through Tauri's asset
  protocol, one allowed file at a time.
- **The copy:** a Rust command makes it with ffmpeg in a `previews` folder under the app cache, and
  streams its progress over a Channel. The folder is emptied at start and at exit.
- **The decisions:** whether a file plays natively, the speed steps and the frame steps are pure
  functions with Node tests. The stage wiring is checked live through the MCP bridge, because the
  repo has no DOM test harness.

**Tech Stack:** Rust 2024 (MSRV 1.89), Tauri 2 (`protocol-asset`, `ipc::Channel`), vanilla ES modules,
`node --test`.

**Spec:** `docs/superpowers/specs/2026-12-04-studio-player-design.md`. The user approved it on
2026-12-04.

## Global Constraints

- **Code style:** code, comments and commits in English. Workspace lints stay: `unsafe_code = forbid`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo fmt --all --check`.
- **Dependencies:**
  - No new crates or npm packages. The only dependency change is the `protocol-asset` feature on
    `tauri`.
  - `tauri` keeps its `Cargo.lock` version (2.12.7).
- **Strings:** every new UI string is in all 27 languages of `app/ui/strings.json`, with `{0}`
  placeholders (`strings.test.mjs`).
- **Disk access:** the asset scope starts empty, and files are allowed one at a time. `forbid_file` is
  never used.
- **Copies:** they live only in `<app cache>/previews`, which is emptied at start and on
  `RunEvent::Exit`.
- **Speeds and keys:**
  - The speeds are exactly 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2.
  - A frame step is 1/fps, or 1/30 s when fps is unknown.
  - Keys: Space, K, J/L, `,`/`.`, then today's ←/→ (Shift 10 s), Home/End, I/O.
- **The copy's format:**
  - Video: H.264 `-preset ultrafast`, CRF 28, at most 720 tall, AAC 128k stereo,
    `-movflags +faststart`, MP4.
  - Sound only: AAC in M4A.
- **Commits:** every commit ends with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` and
  `Claude-Session: https://claude.ai/code/session_01RoTtKKCq9X71gHsqfBLsUr`.

## Review Focus

1. **A file removed while its copy is being made.** The ffmpeg stops, no copy file stays, and no error
   shows on another file. Task 2 `forgetting_a_running_copy_cancels_it`; checked live in Task 6.
2. **Choosing another file during playback.** The old element pauses and no sound goes on in the
   background. Checked live in Tasks 4 and 6.
3. **Space while focus is on a button, the recipe select or a text field.** It must not toggle
   playback twice or steal the control's key. Task 3 `keys_in_form_controls_are_left_to_them`.
4. **A video without fps, or a step past either end.** The step is 1/30 s and stays inside
   [0, duration]. Task 3 `a_frame_step_is_one_frame_inside_the_file`.
5. **A long file that needs a copy, and closing the app while it is made.** Progress shows, scrubbing
   works meanwhile, and closing stops ffmpeg and leaves no file. Task 2
   `clearing_the_previews_folder_removes_it_and_tolerates_none`; checked live in Task 6.

---

### Task 1: The playback copy in the core

**Files:**
- Modify: `crates/morvio-core/src/media.rs`
- Modify: `crates/morvio-core/src/job.rs`. Nothing changes there: `run_pass` stays `pub(crate)` and is
  called from `media.rs`.
- Test: `crates/morvio-core/tests/media.rs` and the unit tests of `media.rs`.

**Interfaces:**
- Produces:
  - `pub fn playback_copy_args(input: &Path, output: &Path, sound_only: bool) -> Vec<String>`
  - `pub fn playback_copy(ffmpeg: &Path, input: &Path, output: &Path, sound_only: bool, cancel: &AtomicBool, on_fraction: impl FnMut(f32)) -> Result<(), Error>`
  - `playback_copy` runs a single `Pass { name: "Playback copy", args, file_to_delete: None }` through
    `crate::job::run_pass(ffmpeg, &pass, None, cancel, on_fraction)`.
  - A cancelled copy returns `Error::Cancelled` and removes its partial output.

- [ ] **Step 1: Write the failing tests**

  The unit test in `media.rs`:
  ```rust
  #[test]
  fn playback_copy_args_ask_for_a_quick_h264_that_plays_from_the_start() {
      let args = playback_copy_args(Path::new("in.avi"), Path::new("out.mp4"), false);
      for wanted in ["libx264", "ultrafast", "+faststart", "aac", "128k"] {
          assert!(args.iter().any(|a| a == wanted), "{wanted} missing from {args:?}");
      }
      assert!(args.iter().any(|a| a.contains("min(720,ih)")));
  }
  ```

  The integration tests in `tests/media.rs` use the file's `make` and `ffmpeg_exe` helpers:
  - `a_playback_copy_of_an_avi_is_h264_at_most_720_tall`:
    - make a 1 s `testsrc=s=1920x1080:r=25` with `sine` as `-c:v mpeg4 -c:a mp3` AVI;
    - copy it;
    - `media::facts` of the copy gives `video_codec == Some("h264")`, `audio_codec == Some("aac")` and
      `height == Some(720)`.
  - `a_playback_copy_of_sound_is_aac`: a 1 s `sine` WAV, copied with `sound_only = true` to `.m4a`,
    gives `audio_codec == Some("aac")` and `video_codec == None`.
  - `a_cancelled_playback_copy_fails_as_cancelled_and_leaves_nothing`: `cancel` is set to `true`
    before the call. The result matches `Err(Error::Cancelled)` and the output does not exist.

- [ ] **Step 2: Run them and watch them fail**

  Run: `cargo test -p morvio-core playback_copy`
  Expected: compile error, `playback_copy_args` / `playback_copy` not found.

- [ ] **Step 3: Implement both functions in `media.rs`**

  - The arguments follow the format in the Global Constraints:
    - start with `-y -v error -progress pipe:1 -i <input>`;
    - for a video, end with `-map 0:v:0 -map 0:a:0? -vf scale=-2:'min(720,ih)'` (the quotes as
      their own argument, the way `grab` builds its filter) and `-f mp4 <output>`;
    - for sound only, end with `-vn ... -f mp4 <output>`.
  - Paths go in the way `ffmpeg::passes` puts them.
  - On `Err`, remove the output file.

- [ ] **Step 4: Run the tests and watch them pass**

  Run: `cargo test -p morvio-core playback_copy`
  Expected: 4 passed.

- [ ] **Step 5: Commit**

  `git add crates/morvio-core && git commit` with the message "Make a playback copy of what the
  window cannot play".

### Task 2: The app's playback commands and the asset protocol

**Files:**
- Create: `app/src-tauri/src/playback.rs`
- Modify:
  - `app/src-tauri/src/main.rs`: `mod playback;`, `.manage(playback::Copies::default())`, clearing
    the folder in `setup`, `playback::stop_all` plus clearing on `RunEvent::Exit`, and three commands
    in `generate_handler!`;
  - `app/src-tauri/src/previews.rs`: `Key`, `key()` and `facts_of()` become `pub(crate)`;
  - `app/src-tauri/Cargo.toml`: `tauri` features `["protocol-asset"]`;
  - `app/src-tauri/tauri.conf.json`: `app.security.assetProtocol = { "enable": true, "scope": [] }`,
    and `media-src 'self' asset: http://asset.localhost` in `csp` and `devCsp`.
- Test: unit tests in `playback.rs`.

**Interfaces:**
- Consumes: `morvio_core::media::playback_copy`, from Task 1.
- Produces:
  - `#[tauri::command] pub fn allow_playback(app: AppHandle, path: PathBuf) -> Result<(), String>`:
    a regular file only, then `app.asset_protocol_scope().allow_file(&path)`.
  - `#[tauri::command] pub async fn playback_copy(app: AppHandle, path: PathBuf, progress: tauri::ipc::Channel<f32>) -> Result<PathBuf, String>`:
    - gives back the copy, already allowed;
    - reuses a copy made for the same `Key`;
    - `sound_only` is `facts.video_codec.is_none()`;
    - the file is named `<counter>.mp4` or `<counter>.m4a`, never after the source path.
  - `#[tauri::command] pub fn drop_playback_copy(app: AppHandle, path: PathBuf)`: cancels a running
    copy of `path` and deletes its made copy.
  - `pub struct Copies` (`Default`) with:
    - `fn forget(&self, path: &Path) -> Option<PathBuf>`: sets the cancel flag of a running copy of
      `path` and hands back the made copy to delete;
    - `pub fn stop_all(&self)`.
  - `pub fn folder(app: &AppHandle) -> Option<PathBuf>`: `app.path().app_cache_dir()?.join("previews")`.
  - `pub fn clear(folder: &Path)`: `remove_dir_all`, where `NotFound` is fine.
  - `fn playable_file(path: &Path) -> Result<(), String>`.

- [ ] **Step 1: Write the failing tests**

  - `only_a_regular_file_is_playable`:
    - `playable_file` of a temp folder is `Err`;
    - of a missing path is `Err`;
    - of a written temp file is `Ok(())`.
  - `forgetting_a_running_copy_cancels_it`:
    - register a running copy of `a.avi` with a flag;
    - `forget("a.avi")` sets the flag;
    - `forget` of another path leaves it alone.
  - `clearing_the_previews_folder_removes_it_and_tolerates_none`:
    - `clear` of a folder holding a file removes the folder;
    - a second `clear` does not panic.

- [ ] **Step 2: Run them and watch them fail**

  Run: `cargo test -p morvio-app playback`
  Expected: compile error, module `playback` items not found.

- [ ] **Step 3: Implement `playback.rs` and wire it into `main.rs`, `Cargo.toml` and `tauri.conf.json`**

  - The copy runs in `tauri::async_runtime::spawn_blocking`.
  - Progress goes through `progress.send(fraction)`.
  - Partial or failed copies are deleted.

- [ ] **Step 4: Run the tests, clippy and a build**

  Run: `cargo test -p morvio-app playback && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo build -p morvio-app`
  Expected: 3 passed, no warnings, and the build succeeds.

- [ ] **Step 5: Commit**

  The message is "Let the window play queue files, and copy what it cannot play".

### Task 3: The player's decisions as pure functions

**Files:**
- Create: `app/ui/player-pure.js`
- Test: `app/ui/tests/player.test.mjs`

**Interfaces:**
- Produces:
  - `export const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2]`
  - `export function nextSpeed(speed, step)`: the neighbour in `SPEEDS` (`step` ±1), clamped at the
    ends.
  - `export function frameStep(at, fps, step, duration)`: `at + step / (fps > 0 ? fps : 30)`, clamped
    to `[0, duration]`.
  - `export function playFrom(at, duration)`: `0` when `at >= duration - 0.01`, else `at`.
  - `export function playsNatively(ext, facts, canPlay)`:
    - `canPlay(type)` returns `''`, `'maybe'` or `'probably'`;
    - the containers and codecs are the spec's table;
    - every video codec is checked with `canPlay` and its type: `h264` is
      `video/mp4; codecs="avc1.640028"`, `hevc` is `video/mp4; codecs="hvc1.1.6.L120.90"`, `av1` is
      `video/mp4; codecs="av01.0.08M.08"`, `vp8` is `video/webm; codecs="vp8"`, and `vp9` is
      `video/webm; codecs="vp9"`;
    - sound codecs are checked against the table only;
    - `pcm_*` counts as PCM.
  - `export function ownsKey(tagName)`: `true` for `INPUT`, `SELECT`, `TEXTAREA` and `BUTTON`, whose
    keys the player leaves alone.

- [ ] **Step 1: Write the failing tests**

  | Test | Asserts |
  |---|---|
  | `an H.264 MP4 plays natively` | `('mp4', { video_codec: 'h264', audio_codec: 'aac' }, yes)` is true |
  | `an AVI needs a copy` | `('avi', { video_codec: 'mpeg4', audio_codec: 'mp3' }, yes)` is false |
  | `an MP4 with AC3 sound needs a copy` | the AC3 MP4 is false |
  | `HEVC plays natively only where the window can` | true with `yes`, false with `() => ''` |
  | `a MOV with H.264 is tried natively` | `'mov'` with h264/aac is true |
  | `an MP3 plays natively; a WMA needs a copy` | the MP3 is true, `('wma', { audio_codec: 'wmav2' }, yes)` is false |
  | `J and L step through the speeds and stop at the ends` | `nextSpeed(1, 1) === 1.25`, `nextSpeed(2, 1) === 2`, `nextSpeed(0.25, -1) === 0.25` |
  | `a_frame_step_is_one_frame_inside_the_file` | `frameStep(1, 25, 1, 10) === 1.04`, `frameStep(1, null, -1, 10)` ≈ `1 - 1/30`, `frameStep(0, 25, -1, 10) === 0`, `frameStep(10, 25, 1, 10) === 10` |
  | `play from the end starts again from 0` | `playFrom(10, 10) === 0`, `playFrom(4, 10) === 4` |
  | `keys_in_form_controls_are_left_to_them` | `ownsKey('BUTTON')`, `ownsKey('SELECT')` and `ownsKey('INPUT')` are true; `ownsKey('DIV')` is false |

  Here `yes = () => 'probably'`.

- [ ] **Step 2: Run them and watch them fail**

  Run: `node --test app/ui/tests/player.test.mjs`
  Expected: fails with `Cannot find module ... player-pure.js`.

- [ ] **Step 3: Implement `player-pure.js`**

- [ ] **Step 4: Run all UI tests**

  Run: `node --test app/ui/tests`
  Expected: `fail 0`. The pass count is 90 plus the new tests.

- [ ] **Step 5: Commit**

  The message is "Decide how a file plays, speed steps and frame steps".

### Task 4: Playing in the stage

**Files:**
- Create: `app/ui/player.js`: the media element, the controls line, the session settings and the copy
  progress.
- Modify:
  - `app/ui/stage.js`: render, load, seek, sharpen, timeline keys, leaving a file;
  - `app/ui/studio.js`: `remove()` calls `drop_playback_copy` for each removed file;
  - `app/ui/style.css`;
  - `app/ui/index.html`: icons;
  - `app/ui/strings.json`.

**Interfaces:**
- Consumes:
  - Task 2's `allow_playback`, `playback_copy` (an `ipc` Channel for progress) and
    `drop_playback_copy`;
  - Task 3's functions;
  - `window.__TAURI__.core.convertFileSrc`.
- Produces, in `player.js`:
  - `export const session = { speed: 1, volume: 1, muted: false }`: read and written by the controls,
    never saved.
  - `export async function mediaFor(path, video)`: allows `path`, then gives back a `<video>` or
    `<audio>` with `preload = 'auto'` and `src = convertFileSrc(path)`, and the session's speed,
    volume and mute applied.

- [ ] **Step 1: Icons and strings**

  - **Icons:** add the `i-play`, `i-pause`, `i-frame-back`, `i-frame-forward`, `i-sound` and `i-mute`
    symbols to the sprite in `index.html`, in the style of the existing ones.
  - **Strings:** add these English values, then the other 26 languages:

    | Key | English |
    |---|---|
    | `Play` | Play |
    | `Pause` | Pause |
    | `PreviousFrame` | Previous frame |
    | `NextFrame` | Next frame |
    | `PlaybackSpeed` | Playback speed |
    | `Volume` | Volume |
    | `Mute` | Mute |
    | `Unmute` | Unmute |
    | `PreparingPlayback` | Preparing playback {0}% |
    | `PlaybackFailed` | This file cannot be played. |

  - Run: `node --test app/ui/tests`
  - Expected: `fail 0`.

- [ ] **Step 2: Native playback in the stage**

  - **Which element:**
    - In `render()`, a timed file whose `playsNatively(file.ext, facts, (t) => document.createElement('video').canPlayType(t))`
      is true gets `view.parts.media`: a `<video>` stacked over the `<img>` with
      `.preview > * { grid-area: 1 / 1 }`. Audio-only files get an `<audio>`.
    - The `<img>` stands in until the `<video>`'s first `seeked`/`loadeddata` at `view.at`.
    - `load()` then requests no `preview` for this file. The filmstrip and the waveform stay.
  - **The controls line** replaces `.clock-line`: ⏮ ▶/⏸ ⏭, the clock and total, a `<select>` of
    `SPEEDS` (`PlaybackSpeed`), and a mute button with a range input (`Volume`). Buttons are labelled
    with the new strings.
  - **Playing and following:**
    - ▶ plays from `playFrom(view.at, duration)`.
    - While it plays, each `requestAnimationFrame` sets `view.at = media.currentTime` and moves the
      playhead and clock without calling `showFrame`.
    - `ended` stops with the playhead at the end.
  - **Seeking:**
    - `seek()` from a drag shows filmstrip frames in the `<img>` above the `<video>`, with a
      `scrubbing` class on `.preview`.
    - The drag end (`sharpen`) sets `media.currentTime` instead of asking ffmpeg, and clears
      `scrubbing` on `seeked`.
    - Playing goes on after the release if it was playing.
  - **Keys:** a `keydown` listener on the stage column skips targets where `ownsKey(target.tagName)`:
    - Space plays or pauses; K pauses;
    - J/L call `nextSpeed`;
    - `,`/`.` call `frameStep` with `facts.fps`, then seek.
  - **Redraws and leaving:**
    - A redraw for the same file moves `before.parts.media` into the new DOM in the same task, so it
      keeps playing.
    - Choosing another file pauses the old element and sets its `src` to `''`.
  - **Check live:**
    - Run: `cargo build -p morvio-app`, copy it into a new `target\menu-test-N`, start it, and through
      the MCP bridge add `Sequence 01.mp4`.
    - Press ▶, then read `media.currentTime` and the clock twice, 1 s apart.
    - Expected: both increase, there is no `BROKEN` image, and the filmstrip drag still shows frames at
      once.

- [ ] **Step 3: Playing from a copy**

  - **Starting it:** ▶ on a timed file that is not native calls `playback_copy` with a Channel.
    `.preview` shows the spinner and `PreparingPlayback` with the rounded percent.
  - **When it is ready:** the copy's path goes through `mediaFor` into `view.parts.media` and plays.
  - **Failures:**
    - A rejection that is not a cancel shows `PlaybackFailed` in the stage.
    - A media `error` on a native file switches to this path once.
  - **Removing a file:** `studio.remove()` invokes `drop_playback_copy` for each removed file's path.
  - **Check live:**
    - Make a 20 s 1080p AVI in the scratchpad (`testsrc` with `sine`, `-c:v mpeg4 -c:a mp3`), add it
      and press ▶.
    - Expected: the percent rises, then it plays.
    - Remove a second such file while its copy is made.
    - Expected: no `.mp4` for it stays in `previews`.

- [ ] **Step 4: Run all checks**

  Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && node --test app/ui/tests`
  Expected: all pass.

- [ ] **Step 5: Commit**

  The message is "Play videos and sounds in the stage".

### Task 5: Playing the Result

**Files:**
- Modify: `app/ui/stage.js` (`pictureToggle`, the controls line's clock).

**Interfaces:**
- Consumes: Task 4's `mediaFor` and the copy path. `shownPicture` stays as it is: Result starts at 0.

- [ ] **Step 1: Wire the Result**

  - **Result:** pauses the source and gets a media element for the made file: native, or else a copy
    with progress. It shows the frame at 0. The clock gives the made file's own time and length. ▶
    plays it. The timeline's playhead stays where it was.
  - **Original, or moving the playhead:** pauses the Result's element, goes back to the source, and
    restores the source clock.
  - **Check live:**
    - Convert the 4K MP4 with a 5 s trim, then press Result and ▶.
    - Expected: the clock counts up to 00:05, and the timeline playhead does not move.
    - Press Original.
    - Expected: the source clock and frame come back.

- [ ] **Step 2: Run all checks** (the same command as Task 4 Step 4). Expected: all pass.

- [ ] **Step 3: Commit**

  The message is "Play the made file from the Result button".

### Task 6: Live check of the whole player

**Files:** none. This is a check only.

- [ ] **Step 1:** Run the spec's live checklist on the user's PC through the MCP bridge:
  - the 4K MP4 plays and the playhead follows;
  - the AVI copy shows progress, then plays;
  - an MP3 plays over its waveform;
  - Space, J, K, L, `,` and `.` work, and Space on the ▶ button or the speed select toggles once;
  - choosing another file stops the sound;
  - scrubbing is instant;
  - Result plays.
- [ ] **Step 2:** Close the app, then check that `<app cache>/previews` does not exist.
  Expected: missing.
- [ ] **Step 3:** Remove the test files from the queue and any History entries made, through the
  History view's ×.
