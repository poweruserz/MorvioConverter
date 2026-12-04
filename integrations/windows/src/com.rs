//! The COM objects Explorer loads: the "Morvio Converter" command and its sub-commands, the class
//! factory and the DLL's exports. Every method body runs inside [`guard`], so a panic becomes
//! `E_FAIL` instead of unwinding into Explorer.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER,
    ERROR_FILE_NOT_FOUND, HMODULE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
    _EXPCMDSTATE, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECS_DISABLED, ECS_ENABLED,
    ECS_HIDDEN, IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand,
    IExplorerCommand_Impl, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{
    BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement,
};

use crate::launch;
use crate::menu::{self, Node, State};
use crate::recipes::{self, Recipe};
use crate::registration;

/// The menu's class, registered under `HKCU\Software\Classes\CLSID`.
pub const CLSID: GUID = GUID::from_u128(0xFCC93CB9_928E_4691_93A2_23C67C17EDB7);
const TITLE: &str = "Morvio Converter";
const OPEN_TITLE: &str = "Open Morvio Converter";

/// Objects alive plus server locks: Explorer may unload the DLL only at zero.
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Held by each object, so [`LIVE`] counts it until it is dropped.
struct Alive;

impl Alive {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Runs a method's body; a panic becomes `E_FAIL`, since unwinding into Explorer would end it.
fn guard<T>(body: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

/// What every command of one menu shares.
struct Context {
    /// `morvio-app.exe` beside this DLL.
    app: PathBuf,
    /// The recipes; `None` reads the user's file at each use, so a saved change shows at once.
    recipes: Option<Vec<Recipe>>,
    /// The last selection asked about and its extensions (`None`: not all in the file system).
    /// Explorer asks every entry about the same selection; reading it once keeps a menu over
    /// thousands of files quick. Holding the array keeps another from taking its address.
    seen: RefCell<Option<(IShellItemArray, Option<BTreeSet<String>>)>>,
}

impl Context {
    fn recipes(&self) -> Vec<Recipe> {
        self.recipes
            .clone()
            .unwrap_or_else(|| recipes::load(recipes::user_file().as_deref()))
    }

    /// The selection's extensions, or `None` when there is none or an item is outside the file
    /// system.
    fn extensions(&self, items: Option<&IShellItemArray>) -> Option<BTreeSet<String>> {
        let items = items?;
        let mut seen = self.seen.borrow_mut();
        if let Some((array, extensions)) = &*seen
            && array.as_raw() == items.as_raw()
        {
            return extensions.clone();
        }
        let extensions = selection(Some(items)).map(|files| menu::extensions(&files));
        *seen = Some((items.clone(), extensions.clone()));
        extensions
    }
}

enum Kind {
    Root,
    Node(Node),
    Separator,
    Open,
}

#[implement(IExplorerCommand)]
struct Command {
    kind: Kind,
    context: Rc<Context>,
    _alive: Alive,
}

impl Command {
    fn create(kind: Kind, context: &Rc<Context>) -> IExplorerCommand {
        Self {
            kind,
            context: Rc::clone(context),
            _alive: Alive::new(),
        }
        .into()
    }

    fn root_state(&self, items: Option<&IShellItemArray>) -> _EXPCMDSTATE {
        let shown = self.context.app.is_file()
            && self.context.extensions(items).is_some_and(|extensions| {
                menu::shown(&menu::tree(&self.context.recipes()), &extensions)
            });
        if shown { ECS_ENABLED } else { ECS_HIDDEN }
    }
}

impl IExplorerCommand_Impl for Command_Impl {
    fn GetTitle(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        guard(|| {
            text(match &self.kind {
                Kind::Root => TITLE,
                Kind::Node(Node::Folder { name, .. }) => name,
                Kind::Node(Node::Recipe(recipe)) => recipe.short_name(),
                Kind::Separator => "",
                Kind::Open => OPEN_TITLE,
            })
        })
    }

    fn GetIcon(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        guard(|| match self.kind {
            Kind::Root => text(&format!("{},0", self.context.app.display())),
            _ => Err(E_NOTIMPL.into()),
        })
    }

    fn GetToolTip(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(match self.kind {
            Kind::Root => CLSID,
            _ => GUID::zeroed(),
        })
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _ok_to_be_slow: BOOL) -> Result<u32> {
        guard(|| {
            let state = match &self.kind {
                Kind::Root => self.root_state(items.as_ref()),
                Kind::Node(node) => {
                    self.context
                        .extensions(items.as_ref())
                        .map_or(ECS_HIDDEN, |extensions| {
                            match menu::state(node, &extensions) {
                                State::Hidden => ECS_HIDDEN,
                                State::Disabled => ECS_DISABLED,
                                State::Enabled => ECS_ENABLED,
                            }
                        })
                }
                Kind::Separator | Kind::Open => ECS_ENABLED,
            };
            Ok(state.0 as u32)
        })
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _context: Ref<IBindCtx>) -> Result<()> {
        guard(|| {
            let (recipe, files) = match &self.kind {
                Kind::Node(Node::Recipe(recipe)) => (
                    Some(recipe.name.as_str()),
                    selection(items.as_ref()).ok_or(E_FAIL)?,
                ),
                Kind::Open => (None, Vec::new()),
                _ => return Ok(()),
            };
            // Lets a Morvio that is already running bring its window to the front.
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            launch::start(&self.context.app, recipe, &files).map_err(|_| E_FAIL.into())
        })
    }

    fn GetFlags(&self) -> Result<u32> {
        let flags = match self.kind {
            Kind::Root | Kind::Node(Node::Folder { .. }) => ECF_HASSUBCOMMANDS,
            Kind::Separator => ECF_ISSEPARATOR,
            _ => ECF_DEFAULT,
        };
        Ok(flags.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        guard(|| {
            let commands = match &self.kind {
                Kind::Root => {
                    let tree = menu::tree(&self.context.recipes());
                    let mut commands: Vec<IExplorerCommand> = tree
                        .into_iter()
                        .map(|node| Command::create(Kind::Node(node), &self.context))
                        .collect();
                    commands.push(Command::create(Kind::Separator, &self.context));
                    commands.push(Command::create(Kind::Open, &self.context));
                    commands
                }
                Kind::Node(Node::Folder { children, .. }) => children
                    .iter()
                    .map(|node| Command::create(Kind::Node(node.clone()), &self.context))
                    .collect(),
                _ => return Err(E_NOTIMPL.into()),
            };
            Ok(Commands::create(commands, 0))
        })
    }
}

#[implement(IEnumExplorerCommand)]
struct Commands {
    commands: Vec<IExplorerCommand>,
    next: AtomicUsize,
    _alive: Alive,
}

impl Commands {
    fn create(commands: Vec<IExplorerCommand>, next: usize) -> IEnumExplorerCommand {
        Self {
            commands,
            next: AtomicUsize::new(next),
            _alive: Alive::new(),
        }
        .into()
    }
}

impl IEnumExplorerCommand_Impl for Commands_Impl {
    fn Next(&self, count: u32, out: *mut Option<IExplorerCommand>, fetched: *mut u32) -> HRESULT {
        let result = guard(|| {
            if out.is_null() {
                return Err(E_POINTER.into());
            }
            let start = self.next.load(Ordering::Relaxed);
            let given = self.commands.iter().skip(start).take(count as usize);
            let mut taken = 0;
            for command in given {
                // The caller's slots hold nothing yet: written, not assigned.
                unsafe { out.add(taken).write(Some(command.clone())) };
                taken += 1;
            }
            self.next.store(start + taken, Ordering::Relaxed);
            if !fetched.is_null() {
                unsafe { fetched.write(taken as u32) };
            }
            Ok(if taken == count as usize {
                S_OK
            } else {
                S_FALSE
            })
        });
        result.unwrap_or_else(|error| error.code())
    }

    fn Skip(&self, count: u32) -> Result<()> {
        self.next.fetch_add(count as usize, Ordering::Relaxed);
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.next.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumExplorerCommand> {
        Ok(Commands::create(
            self.commands.clone(),
            self.next.load(Ordering::Relaxed),
        ))
    }
}

#[implement(IClassFactory)]
struct Factory {
    _alive: Alive,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        guard(|| {
            if object.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { object.write(null_mut()) };
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let context = Rc::new(Context {
                app: app_path(),
                recipes: None,
                seen: RefCell::default(),
            });
            unsafe { Command::create(Kind::Root, &context).query(iid, object) }.ok()
        })
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LIVE.fetch_add(1, Ordering::Relaxed);
        } else {
            // COM pairs every unlock with a lock, so this never goes below zero.
            LIVE.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// `text` as a string the caller frees with `CoTaskMemFree`.
fn text(text: &str) -> Result<PWSTR> {
    unsafe { SHStrDupW(&HSTRING::from(text)) }
}

/// The selected files, or `None` when there is no selection or an item has no file-system path
/// (inside a zip, "This PC").
fn selection(items: Option<&IShellItemArray>) -> Option<Vec<PathBuf>> {
    let items = items?;
    let count = unsafe { items.GetCount() }.ok()?;
    (0..count)
        .map(|index| {
            let item = unsafe { items.GetItemAt(index) }.ok()?;
            let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
            let path = PathBuf::from(OsString::from_wide(unsafe { name.as_wide() }));
            unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
            Some(path)
        })
        .collect()
}

/// `morvio-app.exe` beside this DLL; an empty path when the DLL's own path cannot be found.
fn app_path() -> PathBuf {
    module_path().map_or_else(PathBuf::new, |dll| dll.with_file_name("morvio-app.exe"))
}

/// The file of the module holding this code: the DLL, or the test program in tests.
fn module_path() -> Option<PathBuf> {
    let mut module = HMODULE::default();
    let address = PCWSTR(module_path as *const () as *const u16);
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe { GetModuleHandleExW(flags, address, &mut module) }.ok()?;
    let mut buffer = vec![0u16; 32_768];
    let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    (length > 0 && length < buffer.len())
        .then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}

/// COM asks the DLL for the factory of [`CLSID`].
#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    let result = guard(|| {
        if clsid.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { object.write(null_mut()) };
        if unsafe { clsid.read() } != CLSID {
            return Err(CLASS_E_CLASSNOTAVAILABLE.into());
        }
        let factory: IClassFactory = Factory {
            _alive: Alive::new(),
        }
        .into();
        unsafe { factory.query(iid, object) }.ok()
    });
    result.map_or_else(|error| error.code(), |()| S_OK)
}

/// COM asks whether the DLL may be unloaded.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

/// Adds the menu for the current user (`regsvr32 morvio_shell.dll`).
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    let result = guard(|| {
        let dll = module_path().ok_or(E_FAIL)?;
        for (key, name, data) in registration::values(&dll) {
            let wide: Vec<u16> = data.encode_utf16().chain([0]).collect();
            let error = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(format!(r"Software\Classes\{key}")),
                    &HSTRING::from(name),
                    REG_SZ.0,
                    Some(wide.as_ptr().cast()),
                    (wide.len() * 2) as u32,
                )
            };
            error.ok()?;
        }
        Ok(())
    });
    result.map_or_else(|error| error.code(), |()| S_OK)
}

/// Removes the menu for the current user (`regsvr32 /u morvio_shell.dll`); a key already gone is
/// fine.
#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    let result = guard(|| {
        for key in [registration::clsid_key(), registration::VERB_KEY.to_owned()] {
            let key = HSTRING::from(format!(r"Software\Classes\{key}"));
            let error = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) };
            if error != ERROR_FILE_NOT_FOUND {
                error.ok()?;
            }
        }
        Ok(())
    });
    result.map_or_else(|error| error.code(), |()| S_OK)
}

#[cfg(test)]
mod tests {
    use std::ptr::null_mut;
    use std::sync::Arc;

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::System::SystemServices::SFGAO_FLAGS;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::PropertiesSystem::GETPROPERTYSTOREFLAGS;
    use windows::Win32::UI::Shell::{
        _EXPCMDFLAGS, _EXPCMDSTATE, IEnumShellItems, IShellItem, IShellItemArray_Impl,
        SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists,
        SHCreateShellItemArrayFromShellItem, SHParseDisplayName, SIATTRIBFLAGS,
    };
    use windows::core::{HSTRING, w};

    use super::*;

    fn init() {
        // Each test runs on a thread of its own; a second call on one thread is harmless.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    fn r(name: &str, inputs: &[&str]) -> Recipe {
        Recipe {
            name: name.to_owned(),
            inputs: inputs.iter().map(|&i| i.to_owned()).collect(),
            output: String::new(),
        }
    }

    /// An empty file with this name in a folder of the test's own.
    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("morvio-shell-com-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, b"").unwrap();
        path
    }

    fn items(paths: &[PathBuf]) -> IShellItemArray {
        let pidls: Vec<*mut ITEMIDLIST> = paths
            .iter()
            .map(|path| {
                let mut pidl = null_mut();
                unsafe {
                    SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut pidl, 0, None)
                }
                .unwrap();
                pidl
            })
            .collect();
        let list: Vec<*const ITEMIDLIST> = pidls.iter().map(|&p| p.cast_const()).collect();
        let array = unsafe { SHCreateShellItemArrayFromIDLists(&list) }.unwrap();
        for pidl in pidls {
            unsafe { CoTaskMemFree(Some(pidl.cast_const().cast())) };
        }
        array
    }

    fn root(recipes: Vec<Recipe>, app: PathBuf) -> IExplorerCommand {
        let context = Rc::new(Context {
            app,
            recipes: Some(recipes),
            seen: RefCell::default(),
        });
        Command::create(Kind::Root, &context)
    }

    fn app() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    fn state_of(command: &IExplorerCommand, items: Option<&IShellItemArray>) -> _EXPCMDSTATE {
        _EXPCMDSTATE(unsafe { command.GetState(items, false) }.unwrap() as i32)
    }

    fn title_of(command: &IExplorerCommand) -> String {
        let title = unsafe { command.GetTitle(None) }.unwrap();
        let text = unsafe { title.to_string() }.unwrap();
        unsafe { CoTaskMemFree(Some(title.0.cast_const().cast())) };
        text
    }

    fn flags_of(command: &IExplorerCommand) -> _EXPCMDFLAGS {
        _EXPCMDFLAGS(unsafe { command.GetFlags() }.unwrap() as i32)
    }

    fn children(command: &IExplorerCommand) -> Vec<IExplorerCommand> {
        let list = unsafe { command.EnumSubCommands() }.unwrap();
        let mut children = Vec::new();
        loop {
            let mut one = [None];
            let mut fetched = 0;
            let _ = unsafe { list.Next(&mut one, Some(&mut fetched)) };
            match one {
                [Some(child)] if fetched == 1 => children.push(child),
                _ => return children,
            }
        }
    }

    #[test]
    fn the_root_is_hidden_without_files() {
        init();
        let command = root(vec![r("To Mp4", &["mp4"])], app());
        assert_eq!(state_of(&command, None), ECS_HIDDEN);
    }

    #[test]
    fn the_root_shows_for_a_file_a_recipe_takes() {
        init();
        let command = root(vec![r("Video/To Mp4", &["mp4"])], app());
        assert_eq!(
            state_of(&command, Some(&items(&[temp("a.mp4")]))),
            ECS_ENABLED
        );
        assert_eq!(title_of(&command), "Morvio Converter");
        assert_eq!(flags_of(&command), ECF_HASSUBCOMMANDS);
    }

    #[test]
    fn the_root_hides_when_the_app_is_missing() {
        init();
        let missing = std::env::temp_dir().join("missing-morvio-app.exe");
        let command = root(vec![r("To Mp4", &["mp4"])], missing);
        assert_eq!(
            state_of(&command, Some(&items(&[temp("b.mp4")]))),
            ECS_HIDDEN
        );
    }

    #[test]
    fn an_item_outside_the_file_system_hides_the_root() {
        init();
        let this_pc: IShellItem = unsafe {
            SHCreateItemFromParsingName(w!("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"), None)
        }
        .unwrap();
        let array: IShellItemArray =
            unsafe { SHCreateShellItemArrayFromShellItem(&this_pc) }.unwrap();
        let command = root(vec![r("To Mp4", &["mp4"])], app());
        assert_eq!(state_of(&command, Some(&array)), ECS_HIDDEN);
    }

    #[test]
    fn the_submenu_is_the_tree_then_a_separator_and_open() {
        init();
        let subs = children(&root(vec![r("Video/To Mp4", &["mp4"])], app()));
        assert_eq!(
            subs.iter().map(title_of).collect::<Vec<_>>(),
            ["Video", "", "Open Morvio Converter"]
        );
        assert_eq!(
            subs.iter().map(flags_of).collect::<Vec<_>>(),
            [ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECF_DEFAULT]
        );
    }

    #[test]
    fn a_recipe_is_disabled_for_a_mixed_selection() {
        init();
        let video = &children(&root(vec![r("Video/To Mp4", &["mp4"])], app()))[0];
        let to_mp4 = &children(video)[0];
        assert_eq!(title_of(to_mp4), "To Mp4");
        let mixed = items(&[temp("c.mp4"), temp("d.jpg")]);
        assert_eq!(state_of(to_mp4, Some(&mixed)), ECS_DISABLED);
    }

    #[test]
    fn the_class_factory_makes_the_root() {
        init();
        let mut object = null_mut();
        let found = DllGetClassObject(&CLSID, &IClassFactory::IID, &mut object);
        assert_eq!(found, S_OK);
        let factory = unsafe { IClassFactory::from_raw(object) };
        let command: IExplorerCommand = unsafe { factory.CreateInstance(None) }.unwrap();
        assert_eq!(title_of(&command), "Morvio Converter");
        let other = GUID::from_u128(0x1234);
        assert_eq!(
            DllGetClassObject(&other, &IClassFactory::IID, &mut object),
            CLASS_E_CLASSNOTAVAILABLE
        );
    }

    /// Explorer's selection, counting how often an item is read.
    #[implement(IShellItemArray)]
    struct Counted {
        items: Vec<IShellItem>,
        reads: Arc<AtomicUsize>,
    }

    impl IShellItemArray_Impl for Counted_Impl {
        fn BindToHandler(
            &self,
            _: Ref<IBindCtx>,
            _: *const GUID,
            _: *const GUID,
            _: *mut *mut c_void,
        ) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetPropertyStore(
            &self,
            _: GETPROPERTYSTOREFLAGS,
            _: *const GUID,
            _: *mut *mut c_void,
        ) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetPropertyDescriptionList(
            &self,
            _: *const PROPERTYKEY,
            _: *const GUID,
            _: *mut *mut c_void,
        ) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetAttributes(&self, _: SIATTRIBFLAGS, _: SFGAO_FLAGS) -> Result<SFGAO_FLAGS> {
            Err(E_NOTIMPL.into())
        }
        fn GetCount(&self) -> Result<u32> {
            Ok(self.items.len() as u32)
        }
        fn GetItemAt(&self, index: u32) -> Result<IShellItem> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            Ok(self.items[index as usize].clone())
        }
        fn EnumItems(&self) -> Result<IEnumShellItems> {
            Err(E_NOTIMPL.into())
        }
    }

    #[test]
    fn the_selection_is_read_once_per_menu() {
        init();
        let reads = Arc::new(AtomicUsize::new(0));
        let items = [temp("e.mp4"), temp("f.wav")]
            .iter()
            .map(|path| {
                unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
                    .unwrap()
            })
            .collect();
        let array: IShellItemArray = Counted {
            items,
            reads: Arc::clone(&reads),
        }
        .into();
        let command = root(
            vec![
                r("To Mp4", &["mp4"]),
                r("To Mp3", &["mp4", "wav"]),
                r("Audio/To Ogg", &["wav"]),
            ],
            app(),
        );
        assert_eq!(state_of(&command, Some(&array)), ECS_ENABLED);
        for child in children(&command) {
            state_of(&child, Some(&array));
        }
        assert_eq!(reads.load(Ordering::Relaxed), 2, "each file is read once");
    }

    #[test]
    fn a_panic_becomes_e_fail() {
        let result = guard(|| -> Result<()> { panic!("boom") });
        assert_eq!(result.unwrap_err().code(), E_FAIL);
    }
}

#[cfg(test)]
mod registration_tests {
    use super::*;

    #[test]
    fn the_clsid_text_is_the_clsid() {
        assert_eq!(format!("{{{CLSID:?}}}"), crate::registration::CLSID_TEXT);
    }
}
