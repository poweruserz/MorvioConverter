//! The menu for a selection: recipes in folders, each hidden, greyed or enabled.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::recipes::Recipe;

/// An entry under "Morvio Converter": a submenu for what recipes make, a folder of the recipe
/// names' `/`, or a recipe.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Folder { name: String, children: Vec<Node> },
    Recipe(Recipe),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Hidden,
    Disabled,
    Enabled,
}

/// The submenus for what recipes make, in menu order, and the outputs in each; the app sorts
/// formats the same way (`app/ui/formats.js`).
const KINDS: [(&str, &[&str]); 4] = [
    ("Video", &["avi", "mkv", "mp4", "ogv", "webm"]),
    ("Audio", &["aac", "flac", "mp3", "ogg", "wav"]),
    ("Image", &["avif", "gif", "ico", "jpg", "png", "webp"]),
    ("Document", &["pdf"]),
];

/// Where `output` (any case) is in [`KINDS`].
fn kind(output: &str) -> Option<usize> {
    KINDS
        .iter()
        .position(|(_, outputs)| outputs.iter().any(|o| o.eq_ignore_ascii_case(output)))
}

/// The menu: recipes outside folders in a submenu for what they make ([`KINDS`]), then the
/// user's folders and any recipe of another type, in file order.
pub fn tree(recipes: &[Recipe]) -> Vec<Node> {
    let mut kinds: [Vec<Node>; KINDS.len()] = Default::default();
    let mut rest = Vec::new();
    for node in folders(recipes) {
        let at = match &node {
            Node::Recipe(recipe) => kind(&recipe.output),
            Node::Folder { .. } => None,
        };
        match at {
            Some(i) => kinds[i].push(node),
            None => rest.push(node),
        }
    }
    KINDS
        .iter()
        .zip(kinds)
        .filter(|(_, children)| !children.is_empty())
        .map(|((name, _), children)| Node::Folder {
            name: (*name).to_owned(),
            children,
        })
        .chain(rest)
        .collect()
}

/// The recipes in file order, `A/B/C` as `C` in folder `B` in folder `A`; a folder sits where
/// its first recipe is.
fn folders(recipes: &[Recipe]) -> Vec<Node> {
    let mut nodes = Vec::new();
    for recipe in recipes {
        let mut level = &mut nodes;
        let mut folders = recipe.name.split('/').collect::<Vec<_>>();
        folders.pop();
        for folder in folders {
            let index = level
                .iter()
                .position(|n| matches!(n, Node::Folder { name, .. } if name == folder))
                .unwrap_or_else(|| {
                    level.push(Node::Folder {
                        name: folder.to_owned(),
                        children: Vec::new(),
                    });
                    level.len() - 1
                });
            let Node::Folder { children, .. } = &mut level[index] else {
                unreachable!("the index points at a folder")
            };
            level = children;
        }
        level.push(Node::Recipe(recipe.clone()));
    }
    nodes
}

/// The selected files' extensions, lowercase; `""` stands for a file without one.
pub fn extensions(files: &[PathBuf]) -> BTreeSet<String> {
    files
        .iter()
        .map(|file| {
            file.extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        })
        .collect()
}

/// A recipe is listed when it takes any of the files and enabled when it takes all of them; a
/// folder is listed when anything in it is.
pub fn state(node: &Node, extensions: &BTreeSet<String>) -> State {
    match node {
        Node::Recipe(recipe) => {
            let taken = extensions.iter().filter(|e| recipe.accepts(e)).count();
            match taken {
                0 => State::Hidden,
                n if n == extensions.len() => State::Enabled,
                _ => State::Disabled,
            }
        }
        Node::Folder { children, .. } if shown(children, extensions) => State::Enabled,
        Node::Folder { .. } => State::Hidden,
    }
}

/// Whether any of `nodes` is listed for these extensions.
pub fn shown(nodes: &[Node], extensions: &BTreeSet<String>) -> bool {
    nodes.iter().any(|n| state(n, extensions) != State::Hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str, inputs: &[&str]) -> Recipe {
        Recipe {
            name: name.to_owned(),
            inputs: inputs.iter().map(|&i| i.to_owned()).collect(),
            output: String::new(),
        }
    }

    /// A recipe making `output` from mp4.
    fn makes(name: &str, output: &str) -> Node {
        Node::Recipe(Recipe {
            output: output.to_owned(),
            ..r(name, &["mp4"])
        })
    }

    #[test]
    fn recipes_are_grouped_by_what_they_make() {
        let made = |name, output| match makes(name, output) {
            Node::Recipe(recipe) => recipe,
            Node::Folder { .. } => unreachable!(),
        };
        let recipes = [
            made("To Mp3", "mp3"),
            made("To Mp4", "mp4"),
            made("Small/To Mp4", "mp4"),
            made("To Gif", "gif"),
            made("To Pdf", "pdf"),
            made("To Mkv", "MKV"),
            made("Odd", "xyz"),
        ];
        assert_eq!(
            tree(&recipes),
            [
                folder(
                    "Video",
                    vec![makes("To Mp4", "mp4"), makes("To Mkv", "MKV")]
                ),
                folder("Audio", vec![makes("To Mp3", "mp3")]),
                folder("Image", vec![makes("To Gif", "gif")]),
                folder("Document", vec![makes("To Pdf", "pdf")]),
                folder("Small", vec![makes("Small/To Mp4", "mp4")]),
                makes("Odd", "xyz"),
            ]
        );
    }

    #[test]
    fn a_kind_without_recipes_has_no_submenu() {
        let Node::Recipe(mp3) = makes("To Mp3", "mp3") else {
            unreachable!()
        };
        assert_eq!(
            tree(&[mp3]),
            [folder("Audio", vec![makes("To Mp3", "mp3")])]
        );
    }

    #[test]
    fn every_shipped_recipe_has_a_kind() {
        for recipe in crate::recipes::defaults() {
            assert!(
                kind(&recipe.output).is_some(),
                "{}: {}",
                recipe.name,
                recipe.output
            );
        }
    }

    fn recipe(name: &str, inputs: &[&str]) -> Node {
        Node::Recipe(r(name, inputs))
    }

    fn folder(name: &str, children: Vec<Node>) -> Node {
        Node::Folder {
            name: name.to_owned(),
            children,
        }
    }

    fn set(extensions: &[&str]) -> BTreeSet<String> {
        extensions.iter().map(|&e| e.to_owned()).collect()
    }

    #[test]
    fn folders_nest_in_file_order() {
        let tree = tree(&[
            r("Video/To Mp4", &["mov"]),
            r("To Gif", &["mp4"]),
            r("Video/Small/To Webm", &["mp4"]),
            r("Audio/Small/To Mp3", &["wav"]),
        ]);
        assert_eq!(
            tree,
            vec![
                folder(
                    "Video",
                    vec![
                        recipe("Video/To Mp4", &["mov"]),
                        folder("Small", vec![recipe("Video/Small/To Webm", &["mp4"])]),
                    ]
                ),
                recipe("To Gif", &["mp4"]),
                folder(
                    "Audio",
                    vec![folder(
                        "Small",
                        vec![recipe("Audio/Small/To Mp3", &["wav"])]
                    )]
                ),
            ]
        );
    }

    #[test]
    fn a_recipe_for_every_selected_file_is_enabled() {
        assert_eq!(
            state(&recipe("To Mp3", &["mp4", "mov"]), &set(&["mov", "mp4"])),
            State::Enabled
        );
    }

    #[test]
    fn a_recipe_for_some_selected_files_is_disabled() {
        assert_eq!(
            state(&recipe("To Mp3", &["mp4"]), &set(&["jpg", "mp4"])),
            State::Disabled
        );
    }

    #[test]
    fn a_recipe_for_no_selected_file_is_hidden() {
        assert_eq!(
            state(&recipe("To Mp3", &["mp4"]), &set(&["jpg"])),
            State::Hidden
        );
    }

    #[test]
    fn a_file_without_extension_disables_every_recipe() {
        let exts = extensions(&["C:/v/A.MP4".into(), "C:/v/README".into()]);
        assert_eq!(exts, set(&["", "mp4"]));
        assert_eq!(state(&recipe("To Mp3", &["mp4"]), &exts), State::Disabled);
    }

    #[test]
    fn a_folder_is_hidden_when_all_its_recipes_are() {
        let audio = folder("Audio", vec![recipe("Audio/To Mp3", &["wav"])]);
        assert_eq!(state(&audio, &set(&["mp4"])), State::Hidden);
        assert_eq!(state(&audio, &set(&["wav"])), State::Enabled);
    }

    #[test]
    fn nothing_is_shown_when_no_recipe_fits() {
        let tree = tree(&[r("To Mp3", &["mp4"])]);
        assert!(!shown(&tree, &set(&["xyz"])));
        assert!(!shown(&tree, &BTreeSet::new()));
        assert!(shown(&tree, &set(&["mp4"])));
    }
}
