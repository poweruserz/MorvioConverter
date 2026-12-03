//! The Rust port must build the same ffmpeg arguments as the C# app for every default preset.
//! `golden/ffmpeg.json` comes from `tools/golden-harvest`, which runs the C# code itself.

use std::path::{MAIN_SEPARATOR_STR, Path};

use morvio_core::ffmpeg::{self, HwAccel, split_args};
use morvio_core::{output_path, preset};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    preset: String,
    input_ext: String,
    hw_accel: String,
    passes: Vec<GoldenPass>,
}

#[derive(Deserialize)]
struct GoldenPass {
    name: String,
    args: String,
    file_to_delete: String,
}

#[test]
fn ffmpeg_arguments_match_the_csharp_app_for_every_default_preset() {
    let presets = preset::defaults().unwrap();
    let cases: Vec<Case> = serde_json::from_str(include_str!("golden/ffmpeg.json")).unwrap();
    let folder = Path::new("golden-in");
    let temp = Path::new("golden-temp");
    let mut failures = Vec::new();

    for case in &cases {
        let preset = preset::find(&presets, &case.preset).unwrap();
        let input = folder.join(format!("input.{}", case.input_ext));
        let output = folder.join("output");
        let hw = match case.hw_accel.as_str() {
            "Off" => HwAccel::Off,
            "CUDA" => HwAccel::Cuda,
            "AMF" => HwAccel::Amf,
            other => panic!("unknown hw_accel {other}"),
        };

        // Put the C# app's placeholders back into the paths the port used.
        let input_text = input.to_str().unwrap();
        let output_text = output.to_str().unwrap();
        let temp_prefix = format!("{}{MAIN_SEPARATOR_STR}", temp.to_str().unwrap());
        let normalize = |arg: &str| {
            if arg == input_text {
                "{input}".to_owned()
            } else if arg == output_text {
                "{output}".to_owned()
            } else {
                arg.replace(&temp_prefix, "{temp}/")
            }
        };

        let actual: Vec<(String, Vec<String>, String)> =
            ffmpeg::passes(preset, &input, &output, temp, hw)
                .unwrap()
                .iter()
                .map(|pass| {
                    // Free the gif palette name, as a finished job does.
                    if let Some(file) = &pass.file_to_delete {
                        output_path::release(file);
                    }
                    let file = pass
                        .file_to_delete
                        .as_deref()
                        .map(|f| normalize(f.to_str().unwrap()));
                    (
                        pass.name.to_owned(),
                        pass.args.iter().map(|a| normalize(a)).collect(),
                        file.unwrap_or_default(),
                    )
                })
                .collect();
        let expected: Vec<(String, Vec<String>, String)> = case
            .passes
            .iter()
            .map(|pass| {
                (
                    pass.name.clone(),
                    split_args(&pass.args),
                    pass.file_to_delete.clone(),
                )
            })
            .collect();

        if actual != expected {
            failures.push(format!(
                "{} ({}, {}):\n  expected {expected:?}\n  actual   {actual:?}",
                case.preset, case.input_ext, case.hw_accel
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
