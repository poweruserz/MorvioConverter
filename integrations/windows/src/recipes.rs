//! The recipes the menu lists: the user's `presets.toml`, else the ones Morvio ships with.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// A recipe's name, the inputs it takes and what it makes; the rest of the recipe is the app's
/// business.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Recipe {
    pub name: String,
    #[serde(default)]
    pub inputs: Vec<String>,
    /// The output's extension: `mp3`.
    #[serde(default)]
    pub output: String,
}

impl Recipe {
    /// The name without its folders.
    pub fn short_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// Whether files with this extension (any case, no dot) can be converted with this recipe.
    pub fn accepts(&self, extension: &str) -> bool {
        self.inputs
            .iter()
            .any(|input| input.eq_ignore_ascii_case(extension))
    }
}

/// The presets file's `[[preset]]` tables; unknown fields are ignored, unlike in the app.
#[derive(Deserialize)]
struct File {
    #[serde(default, rename = "preset")]
    presets: Vec<Recipe>,
}

/// The recipes in a presets file, or `None` when it is not one.
pub fn parse(text: &str) -> Option<Vec<Recipe>> {
    toml::from_str::<File>(text).ok().map(|file| file.presets)
}

/// The recipes Morvio ships with.
pub fn defaults() -> Vec<Recipe> {
    parse(include_str!(
        "../../../crates/morvio-core/presets/default.toml"
    ))
    .unwrap_or_default()
}

/// Where the app keeps the user's recipes.
pub fn user_file() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("Morvio").join("presets.toml"))
}

/// The recipes in `user_file` when it exists and can be read, else the defaults, as the app loads
/// them.
pub fn load(user_file: Option<&Path>) -> Vec<Recipe> {
    user_file
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| parse(&text))
        .unwrap_or_else(defaults)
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

    /// A file of its own in the system's temp folder.
    fn scratch(name: &str, text: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("morvio-shell-{name}-{}.toml", std::process::id()));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn the_defaults_are_the_shipped_presets() {
        let names: Vec<String> = defaults().into_iter().map(|r| r.name).collect();
        assert_eq!(names.len(), 73);
        assert_eq!(names[0], "Convert to MKV");
    }

    #[test]
    fn a_missing_user_file_means_the_defaults() {
        assert_eq!(load(Some(Path::new("C:/nowhere/presets.toml"))), defaults());
    }

    #[test]
    fn the_user_file_replaces_the_defaults() {
        let file = scratch(
            "user",
            "[[preset]]\nname = \"Mine/To Ogg\"\noutput = \"ogg\"\ninputs = [\"WAV\"]\n\
             template = \"(p)(f)\"\n\n[preset.settings]\naudio_bitrate = 128\n",
        );
        assert_eq!(
            load(Some(&file)),
            [Recipe {
                output: "ogg".to_owned(),
                ..r("Mine/To Ogg", &["WAV"])
            }]
        );
    }

    #[test]
    fn an_unreadable_user_file_means_the_defaults() {
        let file = scratch("broken", "[[preset");
        assert_eq!(load(Some(&file)), defaults());
    }

    #[test]
    fn a_recipe_takes_its_inputs_in_any_case() {
        let recipe = r("Audio/To Mp3", &["mp4", "WAV"]);
        assert_eq!(recipe.short_name(), "To Mp3");
        assert!(recipe.accepts("MP4") && recipe.accepts("wav"));
        assert!(!recipe.accepts("") && !recipe.accepts("jpg"));
    }
}
