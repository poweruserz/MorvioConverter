# Windows right-click menu Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Right-click files in Explorer, pick a recipe under "Morvio Converter", and the Studio opens converting them.

**Architecture:** A new crate `integrations/windows` (`morvio-shell`, cdylib + rlib) holds platform-free logic (read recipes leniently, build the menu tree and states, build launch arguments, list registry values) and a Windows-only COM module implementing `IExplorerCommand` that Explorer loads. The app gains `--file-list PATH` and re-reads `presets.toml` on each `--preset` launch.

**Tech Stack:** Rust 2024, windows-rs 0.62.2 (`#[implement]`), serde, toml 1.2.3, dirs 7.0.0; Tauri 2 app.

**Spec:** `docs/superpowers/specs/2026-12-04-windows-context-menu-design.md`

## Global Constraints

- Workspace rules: edition 2024, `rust-version = "1.89"` via `*.workspace = true`; `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` clean on Windows, macOS and Linux CI.
- `morvio-shell` must not depend on `morvio-core`. Dependencies, all already in `Cargo.lock`: `serde = { version = "1.0.229", features = ["derive"] }`, `toml = "1.2.3"`, `dirs = "7.0.0"`, and on Windows only `windows = "0.62.2"` plus `windows-core = "0.62.2"`.
- The first build after adding the crate runs without `--locked` so `Cargo.lock` gains `morvio-shell`; commit the lock file with Task 2.
- The workspace keeps `unsafe_code = "forbid"`. `morvio-shell` sets its own `[lints]`: `[lints.rust] unsafe_code = "deny"`, `[lints.clippy] all = { level = "deny", priority = -1 }`; only `src/com.rs` has `#![allow(unsafe_code)]`.
- Fixed labels, English: `Morvio Converter`, `Open Morvio Converter`.
- CLSID `{FCC93CB9-928E-4691-93A2-23C67C17EDB7}` (new; not the C# extension's).
- Registry, all under `HKCU\Software\Classes`: `CLSID\{FCC93CB9-928E-4691-93A2-23C67C17EDB7}\InprocServer32` default = DLL path, `ThreadingModel` = `Apartment`; `*\shell\MorvioConverter`: `ExplorerCommandHandler` = the CLSID, `MUIVerb` = `Morvio Converter`, `MultiSelectModel` = `Player`, `NeverDefault` = empty string.
- The paths move to a list file when the command line would pass 30,000 characters.
- Nothing unwinds into Explorer: every COM method and export body runs inside `catch_unwind`.
- Registering on the user's PC, restarting Explorer and running conversions there each need the user's go-ahead first. File Converter (HKLM, `C:\Program Files\File Converter`) is never touched.
- Commits: short imperative subject; every message ends with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` and
  `Claude-Session: https://claude.ai/code/session_01RoTtKKCq9X71gHsqfBLsUr`.

## Review Focus

1. More than 15 files selected: the entry must still show (`MultiSelectModel=Player`). Pinned by the registry-values test (Task 5) and the 20-file live check (Task 6).
2. Explorer passing no item array to `GetState`: no crash, root hidden. Pinned by `the_root_is_hidden_without_files` (Task 4).
3. A selected item outside the file system (inside a zip, "This PC"): root hidden, no crash. Pinned by `an_item_outside_the_file_system_hides_the_root` (Task 4).
4. Paths with spaces and Turkish letters reach the app unchanged. Pinned by `paths_keep_spaces_and_turkish_letters` (Task 3) and the live check (Task 6).
5. A panic inside a COM method: returns `E_FAIL`, Explorer lives. Pinned by `a_panic_becomes_e_fail` (Task 4).

---

### Task 1: The app takes `--file-list` and re-reads recipes on right-click launches

**Files:**
- Modify: `app/src-tauri/src/main.rs:329-352` (`handle_launch`), tests module at the end.

**Interfaces:**
- Produces: `morvio-app --preset NAME --file-list PATH` queues every non-empty line of PATH (UTF-8, one path per line) as a file, then deletes PATH. Task 3 writes such files.

- [ ] **Step 1: Write the failing tests** in `main.rs`'s `mod tests`:

```rust
#[test]
fn a_file_list_adds_its_paths_and_is_deleted() {
    let list = std::env::temp_dir().join(format!("morvio-list-{}.txt", std::process::id()));
    std::fs::write(&list, "C:/a b/çiçek.mp4\n\nC:/c.mov\n").unwrap();
    let args = ["--preset", "To Mp4", "--file-list", list.to_str().unwrap()].map(String::from);
    let (preset, files) = launch_request(&args, Path::new("C:/"));
    assert_eq!(preset.as_deref(), Some("To Mp4"));
    assert_eq!(files, [PathBuf::from("C:/a b/çiçek.mp4"), PathBuf::from("C:/c.mov")]);
    assert!(!list.exists());
}

#[test]
fn files_on_the_command_line_keep_their_order() {
    let args = ["--preset", "To Mp3", "b.wav", "a.wav"].map(String::from);
    let (_, files) = launch_request(&args, Path::new("C:/music"));
    assert_eq!(files, [PathBuf::from("C:/music/b.wav"), PathBuf::from("C:/music/a.wav")]);
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p morvio-app --locked file_list` and `... keep_their_order`
Expected: compile error, `launch_request` not found.

- [ ] **Step 3: Implement `fn launch_request(args: &[String], cwd: &Path) -> (Option<String>, Vec<PathBuf>)`** — the parsing now inside `handle_launch`, plus `--file-list PATH`: read the file (`cwd.join(PATH)`), push `cwd.join(line)` for each non-empty line, then `remove_file`; a list that cannot be read is logged with `eprintln!` and adds nothing. `handle_launch` calls it. When the preset is `Some`, before `preset::find`, replace the state's presets with `preset::load()` if that returns `Ok` (keep the current list on `Err`); doc comment says why (the menu reads the file; another program may have changed it since startup).

- [ ] **Step 4: Run the app's tests**

Run: `cargo test -p morvio-app --locked`
Expected: all pass, including the two new tests.

- [ ] **Step 5: Commit** `app/src-tauri/src/main.rs` — "Take long selections as a file list and reread recipes on right-click launches".

### Task 2: `morvio-shell` crate with the recipe reader and the menu model

**Files:**
- Create: `integrations/windows/Cargo.toml`, `integrations/windows/src/lib.rs`, `integrations/windows/src/recipes.rs`, `integrations/windows/src/menu.rs`
- Modify: `Cargo.toml` (workspace `members` adds `"integrations/windows"`), `Cargo.lock`

**Interfaces:**
- Produces (`morvio_shell::recipes`):
  - `#[derive(Debug, Clone, PartialEq, Deserialize)] pub struct Recipe { pub name: String, #[serde(default)] pub inputs: Vec<String> }`
  - `impl Recipe { pub fn short_name(&self) -> &str; pub fn accepts(&self, extension: &str) -> bool }` — same rules as `morvio_core::Preset` (text after the last `/`; ASCII case-insensitive match; `""` matches nothing).
  - `pub fn parse(text: &str) -> Option<Vec<Recipe>>` — `[[preset]]` tables, unknown fields ignored.
  - `pub fn defaults() -> Vec<Recipe>` — `include_str!("../../../crates/morvio-core/presets/default.toml")`.
  - `pub fn user_file() -> Option<PathBuf>` — `dirs::config_dir()/Morvio/presets.toml`.
  - `pub fn load(user_file: Option<&Path>) -> Vec<Recipe>` — that file if it exists and parses, else `defaults()`.
- Produces (`morvio_shell::menu`):
  - `#[derive(Debug, Clone, PartialEq)] pub enum Node { Folder { name: String, children: Vec<Node> }, Recipe(Recipe) }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum State { Hidden, Disabled, Enabled }`
  - `pub fn tree(recipes: &[Recipe]) -> Vec<Node>` — file order; `A/B/C` puts `C` in folder `B` in folder `A`; a folder sits where its first recipe is.
  - `pub fn extensions(files: &[PathBuf]) -> BTreeSet<String>` — lowercase, `""` for a file with none.
  - `pub fn state(node: &Node, extensions: &BTreeSet<String>) -> State` — recipe: Hidden if it accepts none of them, Enabled if all, else Disabled; folder: Hidden if every child is Hidden, else Enabled.
  - `pub fn shown(nodes: &[Node], extensions: &BTreeSet<String>) -> bool` — any node not Hidden.
- `lib.rs`: `pub mod menu; pub mod recipes;` (Tasks 3–5 add theirs). `Cargo.toml`: `crate-type = ["cdylib", "rlib"]`, `publish = false`, lints per Global Constraints; Windows deps may wait for Task 4.

- [ ] **Step 1: Write the failing tests** (`recipes.rs` tests use a file in `std::env::temp_dir()` named with the process id; `r(name, inputs)` is a test helper building a `Recipe`):

```rust
// recipes.rs
#[test] fn the_defaults_are_the_shipped_presets() {
    let names: Vec<String> = defaults().into_iter().map(|r| r.name).collect();
    assert_eq!(names.len(), 73);
    assert_eq!(names[0], "To Mkv");
}
#[test] fn a_missing_user_file_means_the_defaults() {
    assert_eq!(load(Some(Path::new("C:/nowhere/presets.toml"))), defaults());
}
#[test] fn the_user_file_replaces_the_defaults() { // file: [[preset]] name="Mine/To Ogg" output="ogg" inputs=["WAV"] template="(p)(f)" + [preset.settings] audio_bitrate=128
    assert_eq!(load(Some(&file)), [r("Mine/To Ogg", &["WAV"])]);
}
#[test] fn an_unreadable_user_file_means_the_defaults() { // file: "[[preset"
    assert_eq!(load(Some(&file)), defaults());
}

// menu.rs
#[test] fn folders_nest_in_file_order() {
    let tree = tree(&[r("Video/To Mp4", &["mov"]), r("To Gif", &["mp4"]), r("Video/Small/To Webm", &["mp4"]), r("Audio/Small/To Mp3", &["wav"])]);
    // Video[To Mp4, Small[To Webm]], To Gif, Audio[Small[To Mp3]]
    assert_eq!(tree, vec![
        folder("Video", vec![recipe("Video/To Mp4", &["mov"]), folder("Small", vec![recipe("Video/Small/To Webm", &["mp4"])])]),
        recipe("To Gif", &["mp4"]),
        folder("Audio", vec![folder("Small", vec![recipe("Audio/Small/To Mp3", &["wav"])])]),
    ]);
}
#[test] fn a_recipe_for_every_selected_file_is_enabled() { assert_eq!(state(&recipe("To Mp3", &["mp4", "mov"]), &set(&["mov", "mp4"])), State::Enabled); }
#[test] fn a_recipe_for_some_selected_files_is_disabled() { assert_eq!(state(&recipe("To Mp3", &["mp4"]), &set(&["jpg", "mp4"])), State::Disabled); }
#[test] fn a_recipe_for_no_selected_file_is_hidden() { assert_eq!(state(&recipe("To Mp3", &["mp4"]), &set(&["jpg"])), State::Hidden); }
#[test] fn a_file_without_extension_disables_every_recipe() {
    let exts = extensions(&["C:/v/A.MP4".into(), "C:/v/README".into()]);
    assert_eq!(exts, set(&["", "mp4"]));
    assert_eq!(state(&recipe("To Mp3", &["mp4"]), &exts), State::Disabled);
}
#[test] fn a_folder_is_hidden_when_all_its_recipes_are() {
    let audio = folder("Audio", vec![recipe("Audio/To Mp3", &["wav"])]);
    assert_eq!(state(&audio, &set(&["mp4"])), State::Hidden);
    assert_eq!(state(&audio, &set(&["wav"])), State::Enabled);
}
#[test] fn nothing_is_shown_when_no_recipe_fits() {
    let tree = tree(&[r("To Mp3", &["mp4"])]);
    assert!(!shown(&tree, &set(&["xyz"])));
    assert!(!shown(&tree, &BTreeSet::new()));
    assert!(shown(&tree, &set(&["mp4"])));
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p morvio-shell` (no `--locked` the first time)
Expected: compile errors for the missing functions.

- [ ] **Step 3: Implement the two modules** per the Interfaces block.

- [ ] **Step 4: Run the checks**

Run: `cargo test -p morvio-shell --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo fmt --all --check`
Expected: all tests pass; no warnings; no diff.

- [ ] **Step 5: Commit** the crate, workspace `Cargo.toml` and `Cargo.lock` — "Add the Windows menu's recipe reader and menu model".

### Task 3: Launch arguments and starting the app

**Files:**
- Create: `integrations/windows/src/launch.rs`; modify `lib.rs` (`pub mod launch;`)

**Interfaces:**
- Consumes: Task 1's `--file-list` format.
- Produces (`morvio_shell::launch`):
  - `pub const MAX_COMMAND_LINE: usize = 30_000;`
  - `pub fn arguments(recipe: &str, files: &[PathBuf]) -> Vec<OsString>` — `["--preset", recipe, files...]`.
  - `pub fn fits(app: &Path, arguments: &[OsString]) -> bool` — `app` and every argument counted with 3 extra characters each (two quotes and a space), total ≤ `MAX_COMMAND_LINE`; `OsStr::len` is a safe over-estimate.
  - `pub fn list_text(files: &[PathBuf]) -> String` — each path (`to_string_lossy`) followed by `\n`.
  - `pub fn start(app: &Path, recipe: Option<&str>, files: &[PathBuf]) -> std::io::Result<()>` — no recipe: no arguments; else `arguments`, or, when they do not fit, `--preset recipe --file-list <new file in temp_dir>` holding `list_text` (file created with `create_new`, name `morvio-files-<pid>-<nanos>.txt`). Spawns with stdin/stdout/stderr null, does not wait.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn arguments_put_the_recipe_before_the_files() {
    assert_eq!(arguments("Audio/To Mp3", &["C:/a.wav".into()]), ["--preset", "Audio/To Mp3", "C:/a.wav"].map(OsString::from));
}
#[test] fn paths_keep_spaces_and_turkish_letters() {
    let path = PathBuf::from("C:/Yaz tatili/çiçek ğüşı.mp4");
    assert_eq!(arguments("To Mp4", &[path.clone()])[2], path.into_os_string());
}
#[test] fn a_few_files_fit_on_the_command_line() {
    let files: Vec<PathBuf> = (0..10).map(|i| format!("C:/videos/clip {i}.mp4").into()).collect();
    assert!(fits(Path::new("C:/Program Files/Morvio/morvio-app.exe"), &arguments("To Mp4", &files)));
}
#[test] fn a_large_selection_does_not_fit() {
    let files: Vec<PathBuf> = (0..1000).map(|i| format!("C:/Users/someone/Pictures/2026/IMG_{i:05}.jpg").into()).collect();
    assert!(!fits(Path::new("C:/Program Files/Morvio/morvio-app.exe"), &arguments("To Png", &files)));
}
#[test] fn the_list_has_one_path_per_line() {
    assert_eq!(list_text(&["C:/a b.mp4".into(), "C:/ç.mov".into()]), "C:/a b.mp4\nC:/ç.mov\n");
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p morvio-shell --locked launch`; expected: compile errors.
- [ ] **Step 3: Implement** per the Interfaces block.
- [ ] **Step 4: Run** `cargo test -p morvio-shell --locked` and clippy; expected: pass, no warnings.
- [ ] **Step 5: Commit** — "Build the menu's launch arguments".

### Task 4: The COM command objects Explorer loads

**Files:**
- Create: `integrations/windows/src/com.rs`; modify `lib.rs` (`#[cfg(windows)] mod com;`), `Cargo.toml` (`[target.'cfg(windows)'.dependencies]` `windows = { version = "0.62.2", features = ["Win32_Foundation", "Win32_System_Com", "Win32_System_LibraryLoader", "Win32_System_Ole", "Win32_UI_Shell", "Win32_UI_Shell_Common", "Win32_UI_WindowsAndMessaging"] }`, `windows-core = "0.62.2"`; add features the code turns out to need).

**Interfaces:**
- Consumes: `recipes::{Recipe, load, user_file}`, `menu::{Node, State, tree, extensions, state, shown}`, `launch::start`.
- Produces (crate-internal, used by Task 5):
  - `pub const CLSID: GUID = GUID::from_u128(0xFCC93CB9_928E_4691_93A2_23C67C17EDB7);`
  - `struct Context { app: PathBuf, recipes: Option<Vec<Recipe>> }` — `recipes: None` reads `load(user_file().as_deref())` at each use; tests pass `Some`.
  - `#[implement(IExplorerCommand)] struct Command { kind: Kind, context: Arc<Context> }` with `enum Kind { Root, Node(Node), Separator, Open }`.
  - `#[implement(IEnumExplorerCommand)]` over a `Vec<IExplorerCommand>`; `#[implement(IClassFactory)] struct Factory;`
  - `fn guard<T>(body: impl FnOnce() -> windows_core::Result<T>) -> windows_core::Result<T>` — `catch_unwind(AssertUnwindSafe(body))`, a panic gives `Err(E_FAIL.into())`. Every trait method and export body goes through it.
  - `fn selection(items: Option<&IShellItemArray>) -> Option<Vec<PathBuf>>` — `None` when no array or any item has no `SIGDN_FILESYSPATH`.
  - `fn app_path() -> PathBuf` — `morvio-app.exe` beside the module holding this code (`GetModuleHandleExW` with `FROM_ADDRESS | UNCHANGED_REFCOUNT`, then `GetModuleFileNameW`); empty path on failure.
  - Exports (`#[unsafe(no_mangle)] extern "system"`): `DllGetClassObject` (the factory for `CLSID`, else `CLASS_E_CLASSNOTAVAILABLE`), `DllCanUnloadNow` (`S_OK` when a global count of live objects plus `LockServer` locks is zero).
- Behaviour by kind:
  - `GetTitle`: Root `Morvio Converter`; folder name; recipe `short_name()`; Open `Open Morvio Converter`; Separator empty. Strings returned through `SHStrDupW` (CoTaskMem).
  - `GetIcon`: Root `"<app>,0"`; others `E_NOTIMPL`. `GetToolTip`: `E_NOTIMPL`. `GetCanonicalName`: Root `CLSID`; others `GUID::zeroed()`.
  - `GetFlags`: Root and folder `ECF_HASSUBCOMMANDS`; Separator `ECF_ISSEPARATOR`; others `ECF_DEFAULT`.
  - `GetState`: Root `ECS_HIDDEN` unless `selection` is `Some`, `app.is_file()` and `shown(tree, extensions)`, then `ECS_ENABLED`; node: `state(...)` mapped Hidden→`ECS_HIDDEN`, Disabled→`ECS_DISABLED`, Enabled→`ECS_ENABLED`, `ECS_HIDDEN` when `selection` is `None`; Separator and Open `ECS_ENABLED`.
  - `EnumSubCommands`: Root → `tree(recipes)` nodes, then Separator, then Open; folder → its children; others `E_NOTIMPL`.
  - `Invoke`: recipe → `AllowSetForegroundWindow(ASFW_ANY)` then `start(app, Some(&recipe.name), &files)` when `selection` is `Some`; Open → the same with `None` and no files; errors map to `E_FAIL`.

- [ ] **Step 1: Write the failing tests** (`#[cfg(test)] mod tests` in `com.rs`; each test initialises COM with `CoInitializeEx(None, COINIT_APARTMENTTHREADED)`; `items(&[paths])` builds an `IShellItemArray` from real temp files; `root(recipes, app)` builds `IExplorerCommand` from `Command { kind: Kind::Root, context }`; the app path is `std::env::current_exe()` unless stated):

```rust
#[test] fn the_root_is_hidden_without_files() { assert_eq!(state_of(&root(..), None), ECS_HIDDEN); }
#[test] fn the_root_shows_for_a_file_a_recipe_takes() {
    let cmd = root(vec![r("Video/To Mp4", &["mp4"])], current_exe());
    assert_eq!(state_of(&cmd, Some(&items(&[temp("a.mp4")]))), ECS_ENABLED);
    assert_eq!(title_of(&cmd), "Morvio Converter");
    assert_eq!(flags_of(&cmd), ECF_HASSUBCOMMANDS);
}
#[test] fn the_root_hides_when_the_app_is_missing() { /* app = temp_dir()/"missing.exe" */ assert_eq!(..., ECS_HIDDEN); }
#[test] fn an_item_outside_the_file_system_hides_the_root() {
    // "This PC": SHCreateItemFromParsingName("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
    assert_eq!(state_of(&cmd, Some(&this_pc_array)), ECS_HIDDEN);
}
#[test] fn the_submenu_is_the_tree_then_a_separator_and_open() {
    let subs = children(&root(vec![r("Video/To Mp4", &["mp4"])], current_exe()));
    assert_eq!(subs.iter().map(title_of).collect::<Vec<_>>(), ["Video", "", "Open Morvio Converter"]);
    assert_eq!(subs.iter().map(flags_of).collect::<Vec<_>>(), [ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECF_DEFAULT]);
}
#[test] fn a_recipe_is_disabled_for_a_mixed_selection() {
    let video = &children(&root(vec![r("Video/To Mp4", &["mp4"])], current_exe()))[0];
    let to_mp4 = &children(video)[0];
    assert_eq!(state_of(to_mp4, Some(&items(&[temp("a.mp4"), temp("b.jpg")]))), ECS_DISABLED);
}
#[test] fn the_class_factory_makes_the_root() { /* DllGetClassObject(&CLSID, &IClassFactory::IID, ..) is S_OK; CreateInstance gives an IExplorerCommand titled "Morvio Converter"; another CLSID gives CLASS_E_CLASSNOTAVAILABLE */ }
#[test] fn a_panic_becomes_e_fail() {
    assert_eq!(guard(|| -> windows_core::Result<()> { panic!("boom") }).unwrap_err().code(), E_FAIL);
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p morvio-shell --locked com`; expected: compile errors.
- [ ] **Step 3: Implement** per the Interfaces block. `GetState` and the rest call through `guard`; nothing in this module blocks or shows UI.
- [ ] **Step 4: Run** `cargo test -p morvio-shell --locked`, clippy, fmt; expected: pass, no warnings. Then `cargo build -p morvio-shell --locked` and check `target/debug/morvio_shell.dll` exports `DllGetClassObject` and `DllCanUnloadNow` (`dumpbin /exports` or `llvm-objdump --private-headers` if available, else `rundll32`-free check via `LoadLibrary` + `GetProcAddress` in a test).
- [ ] **Step 5: Commit** — "Add the Explorer command objects for the Windows menu".

### Task 5: Registration for the current user

**Files:**
- Create: `integrations/windows/src/registration.rs` (platform-free); modify `lib.rs` (`pub mod registration;`), `com.rs` (two exports).

**Interfaces:**
- Produces:
  - `pub const CLSID_TEXT: &str = "{FCC93CB9-928E-4691-93A2-23C67C17EDB7}";`
  - `pub const VERB_KEY: &str = r"*\shell\MorvioConverter";`
  - `pub fn clsid_key() -> String` — `format!(r"CLSID\{CLSID_TEXT}")`.
  - `pub fn values(dll: &Path) -> Vec<(String, &'static str, String)>` — (key under `HKCU\Software\Classes`, value name with `""` for the default value, data), exactly the Global Constraints list.
  - `com.rs`: `DllRegisterServer` writes `values(<this DLL's path>)` with `RegSetKeyValueW(HKEY_CURRENT_USER, "Software\\Classes\\<key>", ...)` as `REG_SZ`; `DllUnregisterServer` deletes `clsid_key()` and `VERB_KEY` trees with `RegDeleteTreeW`, treating "not found" as success. Both through `guard`; add `Win32_System_Registry` to the features.

- [ ] **Step 1: Write the failing tests**

```rust
// registration.rs
#[test] fn the_menu_is_registered_for_the_current_user() {
    let dll = Path::new(r"C:\Morvio\morvio_shell.dll");
    let clsid = r"CLSID\{FCC93CB9-928E-4691-93A2-23C67C17EDB7}";
    assert_eq!(values(dll), [
        (clsid.to_owned(), "", "Morvio Converter context menu".to_owned()),
        (format!(r"{clsid}\InprocServer32"), "", r"C:\Morvio\morvio_shell.dll".to_owned()),
        (format!(r"{clsid}\InprocServer32"), "ThreadingModel", "Apartment".to_owned()),
        (VERB_KEY.to_owned(), "ExplorerCommandHandler", CLSID_TEXT.to_owned()),
        (VERB_KEY.to_owned(), "MUIVerb", "Morvio Converter".to_owned()),
        (VERB_KEY.to_owned(), "MultiSelectModel", "Player".to_owned()),
        (VERB_KEY.to_owned(), "NeverDefault", String::new()),
    ]);
}
// com.rs tests
#[test] fn the_clsid_text_is_the_clsid() { assert_eq!(format!("{{{CLSID:?}}}"), CLSID_TEXT); }
```

- [ ] **Step 2: Run them to see them fail** — compile errors.
- [ ] **Step 3: Implement** per the Interfaces block. The registry writes themselves are not run by tests (they would change the user's registry); Task 6 checks them.
- [ ] **Step 4: Run** the full suite: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `node --test app/ui/tests`; expected: all clean.
- [ ] **Step 5: Commit** — "Register the Windows menu for the current user", then push `rust-core` and wait for CI on all three systems (expected: success).

### Task 6: Live check on this PC (asks the user first)

**Files:** none (a ledger entry and, if something fails, a fix task through systematic debugging).

- [ ] **Step 1: Stage a copy** so Explorer's lock never blocks `cargo`: build `cargo build -p morvio-app -p morvio-shell --locked`, copy `morvio_shell.dll`, `morvio-app.exe` and `pdfium.dll` (if present beside the app) from `target/debug` to `target/menu-test/`.
- [ ] **Step 2: Stop and ask the user** to allow: `regsvr32 /s target\menu-test\morvio_shell.dll` (writes the HKCU keys above), and their part of the check, since Explorer's menu is clicked by them: one video, 20 mixed files (some no recipe takes), and a file with no extension, each via "Show more options" → "Morvio Converter".
- [ ] **Step 3: Verify** after their go-ahead: `reg query "HKCU\Software\Classes\*\shell\MorvioConverter"` lists the four values; the user's three right-clicks show, respectively, an enabled recipe list, the list with greyed recipes, and all recipes greyed; choosing a recipe for one test file opens the Studio converting it, and the output file exists (check through the MCP bridge on port 9223: the job is `done`). Remove the test history entry with the History view's ×.
- [ ] **Step 4: Ask whether to keep the menu.** If not: `regsvr32 /s /u target\menu-test\morvio_shell.dll`, then `reg query` both keys reports them missing.
- [ ] **Step 5: Ledger** the results; nothing to commit unless a fix was needed.
