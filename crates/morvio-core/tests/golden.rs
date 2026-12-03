//! The Rust port must build the same ffmpeg arguments as the C# app for every default preset.
//! `golden/ffmpeg.json` comes from `tools/golden-harvest`, which runs the C# code itself.

use std::path::{MAIN_SEPARATOR_STR, Path};

use morvio_core::OutputType;
use morvio_core::ffmpeg::{self, Extra, HwAccel, split_args};
use morvio_core::preset::{self, Preset};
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

/// Where Morvio deliberately differs from the C# app; everything else must match it exactly.
fn with_intended_changes(preset: &Preset, mut args: Vec<String>) -> Vec<String> {
    let s = &preset.settings;
    if preset.output == OutputType::Webm && !s.enable_ffmpeg_custom_command {
        // VP9 needs yuv420p frames: from a gif, ffmpeg 9 makes gbrap ones, which the encoder rejects.
        match args.iter().position(|a| a == "-vf") {
            Some(vf) => args[vf + 1].push_str(",format=yuv420p"),
            None => {
                let output = args.len() - 1;
                args.splice(
                    output..output,
                    ["-vf".to_owned(), "format=yuv420p".to_owned()],
                );
            }
        }
    }
    args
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
            ffmpeg::passes(preset, &input, &output, temp, hw, Extra::default())
                .unwrap()
                .iter()
                .map(|pass| {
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
                    with_intended_changes(preset, split_args(&pass.args)),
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
