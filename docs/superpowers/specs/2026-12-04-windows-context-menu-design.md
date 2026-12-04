# Windows right-click menu — design

Roadmap step 4, Windows part. Architecture page: https://claude.ai/artifact/NKd68P4RKXAAGh8w75HaeZ
(its order was Linux, Windows, macOS; on 2026-12-04 the user chose Windows first, on their own PC.
macOS waits until they can test on their Mac; Linux comes after Windows).

## Intent

File Converter's main path is the right-click menu: select files in Explorer, pick a preset, done.
Morvio's Studio spec keeps it that way ("The right-click menu stays the fast path") and says
right-click launches open the Studio with the files under "Converting", which
`morvio-app --preset NAME FILE...` already does. What is missing is the menu itself. The C#
extension (`Application/MorvioConverterExtension`, SharpShell, .NET) cannot load the Rust app's
presets and is not part of the rewrite.

Done when, on this Windows 11 PC: right-click one or more files in Explorer, "Show more options",
"Morvio Converter", a recipe, and the Studio opens converting them into a finished output file.

## Goals

- The menu shows the user's current recipes, read when the menu opens, so a recipe saved in the app
  appears at the next right-click with no restart.
- It behaves like the old menu: a "Morvio Converter" submenu with the app icon; recipe folders
  (`/` in a recipe name) as submenus; a recipe is listed when it accepts any selected file and
  enabled only when it accepts every selected file; the whole entry is hidden when no recipe
  accepts any of them; a separator, then "Open Morvio Converter".
- Installed per user (HKCU), no administrator rights, removed as cleanly as it was added.
- The same DLL is meant to work in Windows 11's top-level menu later: step 5 adds the signed package
  that gives the app identity. Whether that menu shows nested submenus and separators the same way
  is checked in step 5; if it does not, step 5 adjusts the DLL.

## Non-goals

- Windows 11's top-level menu now. It needs package identity, so a signed (sparse) MSIX, which is
  step 5. The entry lives under "Show more options" until then. No test certificate is installed on
  this PC.
- Installers and bundling the DLL into them (step 5).
- Linux and macOS menus (later steps, separate designs).
- Right-clicking a folder to convert what is inside it; right-clicking the folder background.
- Per-recipe icons and translating the menu. The old menu was English only and recipe names are
  shown as written in `presets.toml`, so the two fixed labels stay English (`Morvio Converter`,
  `Open Morvio Converter`).

## Anti-goals (failure even if it works)

- Explorer crashes, hangs or slows down on any right-click, Morvio file or not.
- The menu offers a recipe that then fails for part of the selection.
- File Converter's own menu (installed in HKLM by its installer) is changed or removed.

## Approaches

The user picked A on 2026-12-04.

- **A. A small Rust DLL implementing `IExplorerCommand` (chosen).** The architecture page's choice.
  Registered per user as an `ExplorerCommandHandler` verb it appears in the classic menu now, and
  the same class is what an MSIX manifest declares for the top-level menu in step 5. Costs: the code
  runs inside Explorer (a fault there takes Explorer down, so the DLL is kept small and every entry
  point catches panics); a loaded DLL cannot be overwritten, so replacing it needs Explorer to let
  it go (it unloads when idle, or Explorer is restarted); the crate needs `unsafe`.
- **B. Static registry verbs written by the app, no DLL.** Nothing runs in Explorer. Rejected:
  it never reaches the top-level menu, so step 5 would replace it with A anyway; Explorer starts
  the app once per selected file and, by default, hides such verbs when more than 15 files are
  selected; mixed selections cannot be greyed per recipe.
- **C. A classic `IContextMenu` handler under `shellex\ContextMenuHandlers`, as the C# extension
  is.** Rejected: older API, never reaches the top-level menu, and needs owner-drawn menu code.

## Design

### Pieces

- **New crate `integrations/windows`, package `morvio-shell`**, `crate-type = ["cdylib", "rlib"]`,
  output `morvio_shell.dll`. A workspace member. It does **not** depend on `morvio-core`: that
  crate pulls in image codecs, pdfium and libwebp, far too much to load into Explorer.
  - A platform-independent module (built and tested on all three CI systems) holds the logic: read
    the recipes, build the menu tree for a set of selected paths, and build the launch arguments.
  - A `#[cfg(windows)]` COM module holds the `IExplorerCommand` / `IEnumExplorerCommand` objects,
    the class factory and the DLL exports. It is the only place `unsafe` is allowed: the crate sets
    its own lints (`unsafe_code = "deny"`, clippy `all = "deny"` as in the workspace) and the COM
    module alone has `#![allow(unsafe_code)]`. The workspace keeps `unsafe_code = "forbid"` for
    every other crate.
  - Dependencies already in `Cargo.lock`: `windows` 0.62 (the version Tauri uses, with the shell,
    COM and registry features added), `serde`, `toml`, `dirs`.
- **The app (`app/src-tauri`)** gains one launch argument, `--file-list PATH`, for selections too
  long for a command line (below), and re-reads the recipes file on each `--preset` launch (below).
  Nothing else in the app changes.

### Reading the recipes

The DLL reads the same list the app loads: `dirs::config_dir()/Morvio/presets.toml` when that file
exists, else the default presets, embedded with
`include_str!` of `crates/morvio-core/presets/default.toml`. If the user's file cannot be read, the
defaults are used, as the app does (the app also moves the broken file aside; the DLL only reads).
Only `name` and `inputs` are parsed; other fields are ignored. The file is read at each right-click
(it is about 30 KB); no cache.

Two ways the menu and the app could disagree, and how each is handled:

- **The app is already running and the file changed behind it** (`morvio import-settings`, or a
  hand edit). The app reads the file only at startup and when it saves, so it would convert with
  its old list. Fix: on every launch carrying `--preset`, the app reads `presets.toml` again before
  looking the recipe up; if that read fails it keeps the list it has. This costs one file read per
  right-click launch.
- **The file is one the app refuses** (strict parsing: an unknown field or value, only possible by
  editing it by hand). The DLL's lenient read still lists the user's recipes; the app falls back to
  the defaults, as it does today for any way of converting, so a recipe only the user had fails
  with the app's "no recipe named" message. Accepted: parsing the full format in the DLL would mean
  moving the recipe types out of `morvio-core` into a crate both share, a refactor this rare,
  self-inflicted case does not pay for. Cost if wrong: after a bad hand edit, the menu shows the
  user's recipes but converts with the defaults until they fix the file, as the app already does.

### The menu

For the selection, the DLL takes each item's file-system path (`SIGDN_FILESYSPATH`). Items with no
such path (inside a zip, a phone, a library root) make the whole entry hidden. Each file's
extension is compared ignoring ASCII case with each recipe's `inputs`; a file with no extension is
accepted by no recipe.

- Root "Morvio Converter", icon `morvio-app.exe,0`, hidden (`ECS_HIDDEN`) when no recipe accepts
  any selected file, or when `morvio-app.exe` is not next to the DLL.
- Recipes outside folders go into a submenu for what they make: Video, Audio, Image (GIF included,
  as in the app) or Document, in that order, each in file order; a kind with no recipe has no
  submenu. The user asked for this after the live check (2026-12-04): the old menu's one long
  list is hard to scan. Names keep the recipe's own spelling ("To Mp3"), as the app shows them.
- Then the user's folders, in file order; a name `A/B/C` puts `C` in submenu `B` inside submenu
  `A`, each folder placed where its first recipe is. A recipe whose output is not a known type stays
  at this level too. A recipe is listed if it accepts at least one selected file and
  enabled (`ECS_ENABLED`) only if it accepts all of them, else `ECS_DISABLED`. Folders whose
  recipes are all unlisted are not shown.
- A separator (`ECF_ISSEPARATOR`), then "Open Morvio Converter", which starts the app with no
  arguments (it shows the Studio; Recipes is one click away there).

### Launching

`morvio-app.exe` is the file next to the DLL (found through the DLL's own module path). Invoking a
recipe runs it, without waiting, as `morvio-app.exe --preset "<full recipe name>" <path>...`, with
stdin, stdout and stderr null. Before starting it the DLL calls `AllowSetForegroundWindow(ASFW_ANY)`,
so that a Morvio already running (the new process hands its arguments to it and exits) may bring
its window to the front.

When the command line would pass 30,000 characters (Windows' limit is 32,767), the paths go instead
into a new UTF-8 file in the temp folder, one path per line, and the app gets
`--preset "<name>" --file-list <file>`. The app reads the file, deletes it, and queues the paths as
if they had been on the command line.

### Registration

`DllRegisterServer` / `DllUnregisterServer`, so `regsvr32 morvio_shell.dll` adds the menu and
`regsvr32 /u morvio_shell.dll` removes it, for the current user only, under
`HKCU\Software\Classes`:

- `CLSID\{new CLSID}` with `InprocServer32` = the DLL's path, `ThreadingModel` = `Apartment`.
  A new CLSID; not the C# extension's.
- `*\shell\MorvioConverter` with `ExplorerCommandHandler` = that CLSID, `MUIVerb` =
  `Morvio Converter`, `MultiSelectModel` = `Player` (so the entry stays when many files are
  selected), `NeverDefault`.

Unregistering deletes exactly these keys. File Converter's HKLM handler is not touched, so both
menus show side by side.

### Not crashing Explorer

Every COM method and DLL export runs its body inside `std::panic::catch_unwind` and returns
`E_FAIL` (or the export's failure value) on a panic; nothing unwinds into Explorer. No method
blocks: no waiting on the started process, no network, no dialogs. `DllCanUnloadNow` counts live
objects and server locks, so Explorer can unload the DLL when idle.

## Testing

- Platform-independent unit tests: menu tree for single, mixed and no-extension selections; nested
  folders; hidden root; argument building with spaces and non-ASCII (Turkish) characters; the switch
  to `--file-list` past 30,000 characters.
- Windows-only tests that create the COM object in-process (through the class factory) and drive it
  through `IExplorerCommand` with a shell item array made from temporary files: titles, states,
  sub-commands, separator.
- App tests: `--file-list` queues every listed path and deletes the file; a `--preset` launch uses
  a recipe added to `presets.toml` after startup.
- Live, on this PC, only with the user's go-ahead each time it touches their system: register the
  debug DLL, right-click one file, 20 mixed files, and a file with no extension in Explorer, convert
  one, then unregister and check the keys are gone. Explorer keeps a loaded DLL locked, so the
  registered DLL is a copy placed with a copy of the debug app (and what it loads next to itself,
  such as pdfium) in a folder of its own under `target/`; `cargo build` keeps writing
  `target/debug` freely. Replacing that copy while Explorer holds it may need Explorer restarted,
  which also needs the user's go-ahead.
- CI: the crate builds and its tests run on Windows, macOS and Linux (the COM part only on Windows);
  fmt and clippy `-D warnings` stay clean.

## Calls made by the author, not the user

Each can be corrected; the user picked only approach A and Windows first.

- The two fixed labels stay English (`Morvio Converter`, `Open Morvio Converter`), as the old menu
  was; recipe names are shown as written.
- The last item opens the Studio, not the Recipes view directly (the old one opened preset
  settings); opening a view from the command line would need the window to learn it on startup.
- A file with no extension makes every recipe disabled, where the old menu ignored such files and
  converted the rest.
- Registration through `regsvr32`, per user; no app setting to switch the menu on or off.
- A lenient recipe read in the DLL instead of sharing the app's parser (see Reading the recipes).
- The app re-reads `presets.toml` on each right-click launch.
- The `--file-list` switch at 30,000 characters.

## Left to the builder

Folder icons (none is fine); the exact `IEnumExplorerCommand` implementation; how the DLL finds its
own path; the temp list file's name (unique, created new); how the Windows-only tests build their
shell item arrays; the CLSID value.
