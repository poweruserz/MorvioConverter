//! What `regsvr32 morvio_shell.dll` writes, for the current user only, under
//! `HKCU\Software\Classes`; `regsvr32 /u` deletes the two keys.

use std::path::Path;

/// The class Explorer creates for the menu; `com::CLSID` is the same GUID.
pub const CLSID_TEXT: &str = "{FCC93CB9-928E-4691-93A2-23C67C17EDB7}";
/// The verb on every file type (`*`): Explorer asks the class above for the menu.
pub const VERB_KEY: &str = r"*\shell\MorvioConverter";

pub fn clsid_key() -> String {
    format!(r"CLSID\{CLSID_TEXT}")
}

/// Each value to write: the key under `HKCU\Software\Classes`, the value's name (`""` for the
/// key's default value) and its text.
pub fn values(dll: &Path) -> Vec<(String, &'static str, String)> {
    let clsid = clsid_key();
    let server = format!(r"{clsid}\InprocServer32");
    let verb = || VERB_KEY.to_owned();
    vec![
        (clsid, "", "Morvio Converter context menu".to_owned()),
        (server.clone(), "", dll.display().to_string()),
        (server, "ThreadingModel", "Apartment".to_owned()),
        (verb(), "ExplorerCommandHandler", CLSID_TEXT.to_owned()),
        (verb(), "MUIVerb", "Morvio Converter".to_owned()),
        // Keeps the entry when more than 15 files are selected.
        (verb(), "MultiSelectModel", "Player".to_owned()),
        (verb(), "NeverDefault", String::new()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_is_registered_for_the_current_user() {
        let dll = Path::new(r"C:\Morvio\morvio_shell.dll");
        let clsid = r"CLSID\{FCC93CB9-928E-4691-93A2-23C67C17EDB7}";
        assert_eq!(clsid_key(), clsid);
        assert_eq!(
            values(dll),
            [
                (
                    clsid.to_owned(),
                    "",
                    "Morvio Converter context menu".to_owned()
                ),
                (
                    format!(r"{clsid}\InprocServer32"),
                    "",
                    r"C:\Morvio\morvio_shell.dll".to_owned()
                ),
                (
                    format!(r"{clsid}\InprocServer32"),
                    "ThreadingModel",
                    "Apartment".to_owned()
                ),
                (
                    VERB_KEY.to_owned(),
                    "ExplorerCommandHandler",
                    CLSID_TEXT.to_owned()
                ),
                (
                    VERB_KEY.to_owned(),
                    "MUIVerb",
                    "Morvio Converter".to_owned()
                ),
                (VERB_KEY.to_owned(), "MultiSelectModel", "Player".to_owned()),
                (VERB_KEY.to_owned(), "NeverDefault", String::new()),
            ]
        );
    }
}
