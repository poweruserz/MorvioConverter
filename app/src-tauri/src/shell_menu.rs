//! Explorer's right-click menu, turned on and off in Settings: `regsvr32` runs the menu's DLL next
//! to the app (`integrations/windows`), which writes or deletes its keys under
//! `HKCU\Software\Classes`, so no administrator rights are needed.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The verb `morvio_shell.dll` registers (`registration::VERB_KEY` there).
const VERB_KEY: &str = r"HKCU\Software\Classes\*\shell\MorvioConverter";

/// The menu's DLL beside the app; `None` off Windows or when it is missing.
fn dll() -> Option<PathBuf> {
    let dll = std::env::current_exe()
        .ok()?
        .with_file_name("morvio_shell.dll");
    (cfg!(windows) && dll.is_file()).then_some(dll)
}

/// `command` without a console window: the app has none to lend it.
fn quiet(mut command: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// Whether the menu is on; `None` when this app has no menu to add, so Settings shows no switch.
#[tauri::command]
pub async fn shell_menu() -> Option<bool> {
    dll()?;
    let mut reg = Command::new("reg");
    reg.args(["query", VERB_KEY, "/v", "ExplorerCommandHandler"]);
    Some(quiet(reg).status().is_ok_and(|status| status.success()))
}

/// Adds the menu (`on`) or removes it; Explorer shows the change at the next right-click.
#[tauri::command]
pub async fn set_shell_menu(on: bool) -> Result<(), String> {
    let dll = dll().ok_or("morvio_shell.dll is not next to the app")?;
    let mut regsvr32 = Command::new("regsvr32");
    regsvr32.arg("/s");
    if !on {
        regsvr32.arg("/u");
    }
    let status = quiet(regsvr32)
        .arg(dll)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("regsvr32 failed: {status}"))
    }
}
