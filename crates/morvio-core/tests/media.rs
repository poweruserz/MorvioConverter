//! Facts and previews of real files, made with ffmpeg's test sources.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use morvio_core::ffmpeg::{Extra, HwAccel};
use std::sync::atomic::AtomicBool;

use morvio_core::{OutputType, estimate, ffmpeg, job, media, preset};

/// A fresh folder for one test, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("morvio-media-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp folder");
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg_exe() -> PathBuf {
    ffmpeg::locate(None)
}

/// Runs ffmpeg with `args` and then writes `output`.
fn make(output: &Path, args: &[&str]) {
    let status = Command::new(ffmpeg_exe())
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(output)
        .status()
        .expect("ffmpeg runs");
    assert!(
        status.success(),
        "ffmpeg could not make {}",
        output.display()
    );
}

#[test]
fn facts_of_a_generated_video() {
    let folder = Folder::new("facts");
    let video = folder.0.join("Tatil 2026.mov");
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=320x240:r=25:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=d=3",
        ],
    );
    let facts = media::facts(&ffmpeg_exe(), &video).expect("facts");
    assert_eq!(
        (facts.width, facts.height, facts.fps),
        (Some(320), Some(240), Some(25.0))
    );
    assert!(
        facts.duration.is_some_and(|d| (d - 3.0).abs() < 0.1),
        "{facts:?}"
    );
    assert_eq!(facts.audio_channels, Some(1));
}

#[test]
fn waveform_has_the_requested_count() {
    let folder = Folder::new("waveform");
    let audio = folder.0.join("Röportaj kaydı.wav");
    make(&audio, &["-f", "lavfi", "-i", "sine=d=2"]);
    let peaks = media::waveform(&ffmpeg_exe(), &audio, 1000).expect("waveform");
    assert_eq!(peaks.len(), 1000);
    assert!(
        peaks.iter().any(|&peak| peak > 0.05),
        "a sine is not silence"
    );
}

#[test]
fn filmstrip_of_a_ten_minute_video_is_fast() {
    let folder = Folder::new("filmstrip-long");
    let video = folder.0.join("Tatil 2026.mp4");
    // A keyframe every 2 s, as camera and phone videos have.
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=64x36:r=10:d=600",
            "-g",
            "20",
        ],
    );
    let start = Instant::now();
    let frames = media::filmstrip(&ffmpeg_exe(), &video, 600.0, 40, 160).expect("filmstrip");
    assert!(start.elapsed().as_secs() < 15, "took {:?}", start.elapsed());
    assert_eq!(frames.len(), 40);
    assert!(
        frames.iter().all(|frame| frame.starts_with(&[0xFF, 0xD8])),
        "every frame is a JPEG"
    );
}

#[test]
fn filmstrip_of_a_video_without_sound() {
    let folder = Folder::new("filmstrip-silent");
    let video = folder.0.join("Ekran kaydı.mp4");
    make(&video, &["-f", "lavfi", "-i", "testsrc=s=320x240:r=25:d=2"]);
    let frames = media::filmstrip(&ffmpeg_exe(), &video, 2.0, 4, 160).expect("filmstrip");
    assert_eq!(frames.len(), 4);
}

#[test]
fn still_of_a_png_is_a_jpeg_of_the_given_width() {
    let folder = Folder::new("still");
    let png = folder.0.join("Kapadokya.png");
    image::RgbaImage::from_pixel(640, 480, image::Rgba([200, 120, 40, 255]))
        .save(&png)
        .expect("png");
    let jpeg = media::still(&ffmpeg_exe(), &png, 160).expect("still");
    let image =
        image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).expect("a JPEG");
    assert_eq!((image.width(), image.height()), (160, 120));
}

fn jpeg_size(jpeg: &[u8]) -> (u32, u32) {
    let image =
        image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).expect("a JPEG");
    (image.width(), image.height())
}

#[test]
fn a_still_smaller_than_asked_keeps_its_size() {
    let folder = Folder::new("still-small");
    let png = folder.0.join("Simge.png");
    image::RgbaImage::from_pixel(100, 80, image::Rgba([200, 120, 40, 255]))
        .save(&png)
        .expect("png");
    let jpeg = media::still(&ffmpeg_exe(), &png, 160).expect("still");
    assert_eq!(jpeg_size(&jpeg), (100, 80));
}

#[test]
fn a_frame_of_a_small_video_keeps_its_size() {
    let folder = Folder::new("frame-small");
    let video = folder.0.join("Küçük.mp4");
    make(&video, &["-f", "lavfi", "-i", "testsrc=s=64x36:r=10:d=1"]);
    let jpeg = media::frame(&ffmpeg_exe(), &video, 0.5, 160).expect("frame");
    assert_eq!(jpeg_size(&jpeg), (64, 36));
}

/// ffmpeg 9 reads an AVIF with transparency, like a tiled phone photo, as a stream group that it
/// joins with a filter graph of its own; a picture of it must not add a filter of its own.
#[test]
fn still_of_an_avif_with_transparency_works() {
    let folder = Folder::new("still-avif");
    let avif = folder.0.join("Logo.avif");
    make(
        &avif,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=320x240:r=1,format=yuva420p",
            "-filter_complex",
            "[0]split[c][x];[x]alphaextract[a]",
            "-map",
            "[c]",
            "-map",
            "[a]",
            "-frames:v",
            "1",
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
        ],
    );
    let jpeg = media::still(&ffmpeg_exe(), &avif, 160).expect("still");
    assert_eq!(jpeg_size(&jpeg), (160, 120));
}

/// Converts `input` to an mp4 that fits within `max_height`, with the passes the app would run.
fn mp4_within(folder: &Folder, input: &Path, max_height: i32) -> PathBuf {
    let mut mp4 = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Mp4)
        .unwrap();
    mp4.settings.video_max_height = max_height;
    let output = folder.0.join(format!("within {max_height}.mp4"));
    for pass in ffmpeg::passes(
        &mp4,
        input,
        &output,
        &folder.0,
        HwAccel::Off,
        Extra::default(),
    )
    .unwrap()
    {
        let run = Command::new(ffmpeg_exe())
            .args(&pass.args)
            .output()
            .expect("ffmpeg runs");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    output
}

#[test]
fn max_height_shrinks_a_taller_video() {
    let folder = Folder::new("max-height");
    let video = folder.0.join("Tatil 2026.mov");
    make(
        &video,
        &["-f", "lavfi", "-i", "testsrc=s=1280x720:r=10:d=1"],
    );
    let facts = media::facts(&ffmpeg_exe(), &mp4_within(&folder, &video, 480)).unwrap();
    assert_eq!(facts.height, Some(480));
    let width = facts.width.unwrap();
    assert!(
        width.abs_diff(853) <= 1 && width.is_multiple_of(2),
        "{width}"
    );
}

#[test]
fn max_height_never_enlarges() {
    let folder = Folder::new("max-height-small");
    let video = folder.0.join("Tatil 2026.mov");
    make(
        &video,
        &["-f", "lavfi", "-i", "testsrc=s=1280x720:r=10:d=1"],
    );
    let facts = media::facts(&ffmpeg_exe(), &mp4_within(&folder, &video, 1080)).unwrap();
    assert_eq!((facts.width, facts.height), (Some(1280), Some(720)));
}

#[test]
fn max_height_keeps_an_odd_height_even() {
    let folder = Folder::new("max-height-odd");
    let video = folder.0.join("Ekran kaydı.mov");
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=641x361:r=10:d=1",
            "-c:v",
            "mpeg4",
        ],
    );
    let facts = media::facts(&ffmpeg_exe(), &mp4_within(&folder, &video, 1080)).unwrap();
    assert_eq!(facts.height, Some(360));
}

#[test]
fn a_fitted_video_is_under_the_target() {
    let folder = Folder::new("fit");
    let video = folder.0.join("Tatil 2026.mov");
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=640x360:r=25:d=20",
            "-f",
            "lavfi",
            "-i",
            "sine=d=20",
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
        ],
    );
    let mut mp4 = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Mp4)
        .unwrap();
    mp4.settings.target_size = 1_000_000;
    let outputs = job::prepare(&mp4, &video).unwrap();
    let cancel = AtomicBool::new(false);
    job::convert(
        &ffmpeg_exe(),
        &mp4,
        &video,
        &outputs,
        HwAccel::Off,
        None,
        &cancel,
        |_, _| {},
    )
    .unwrap();
    let size = std::fs::metadata(&outputs[0]).unwrap().len();
    assert!(size <= 1_000_000, "{size}");
    assert!(
        size > 500_000,
        "a fit should use most of the target: {size}"
    );
}

#[test]
fn a_video_estimate_is_near_the_real_size() {
    let folder = Folder::new("estimate");
    let video = folder.0.join("Tatil 2026.mov");
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=640x360:r=25:d=20",
            "-f",
            "lavfi",
            "-i",
            "sine=d=20",
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
        ],
    );
    let mp4 = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Mp4)
        .unwrap();
    let cancel = AtomicBool::new(false);
    let facts = media::facts(&ffmpeg_exe(), &video).unwrap();
    let guess = estimate::estimate(&ffmpeg_exe(), &mp4, &video, &facts, None, &cancel)
        .unwrap()
        .unwrap();
    let outputs = job::prepare(&mp4, &video).unwrap();
    job::convert(
        &ffmpeg_exe(),
        &mp4,
        &video,
        &outputs,
        HwAccel::Off,
        None,
        &cancel,
        |_, _| {},
    )
    .unwrap();
    let actual = std::fs::metadata(&outputs[0]).unwrap().len();
    let ratio = guess as f64 / actual as f64;
    assert!(
        (0.5..2.0).contains(&ratio),
        "estimate {guess}, actual {actual}"
    );
}

#[test]
fn an_image_estimate_is_its_converted_size() {
    let folder = Folder::new("estimate-image");
    let png = folder.0.join("Kapadokya.png");
    make(
        &png,
        &["-f", "lavfi", "-i", "testsrc=s=640x480", "-frames:v", "1"],
    );
    let jpg = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Jpg)
        .unwrap();
    let facts = media::facts(&ffmpeg_exe(), &png).unwrap();
    let guess = estimate::estimate(
        &ffmpeg_exe(),
        &jpg,
        &png,
        &facts,
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(guess.is_some_and(|bytes| bytes > 1000), "{guess:?}");
}

#[test]
fn a_gif_estimate_of_a_long_video_works() {
    let folder = Folder::new("estimate-gif");
    let video = folder.0.join("Tatil 2026.mov");
    make(&video, &["-f", "lavfi", "-i", "testsrc=s=160x90:r=10:d=12"]);
    let gif = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Gif)
        .unwrap();
    let facts = media::facts(&ffmpeg_exe(), &video).unwrap();
    let guess = estimate::estimate(
        &ffmpeg_exe(),
        &gif,
        &video,
        &facts,
        None,
        &AtomicBool::new(false),
    );
    assert!(matches!(guess, Ok(Some(bytes)) if bytes > 0), "{guess:?}");
}

#[test]
fn the_preview_is_the_frame_under_the_playhead() {
    let folder = Folder::new("exact-frame");
    let video = folder.0.join("Röportaj kaydı.mp4");
    // Red for a second, blue for two, then green; keyframes only at 0 and 3 s.
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x36:r=10:d=1",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x36:r=10:d=2",
            "-f",
            "lavfi",
            "-i",
            "color=c=lime:s=64x36:r=10:d=1",
            "-filter_complex",
            "[0][1][2]concat=n=3:v=1:a=0",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "1000",
            "-sc_threshold",
            "0",
            "-force_key_frames",
            "0,3",
        ],
    );
    let jpeg = media::exact_frame(&ffmpeg_exe(), &video, 1.5, 64).unwrap();
    let picture = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    let [r, g, b] = picture.get_pixel(32, 18).0;
    assert!(b > 150 && r < 100 && g < 100, "{r} {g} {b}");
}

#[test]
fn a_thumbnail_past_the_last_keyframe_is_that_keyframe() {
    let folder = Folder::new("last-keyframe");
    let video = folder.0.join("Ekran kaydı.mp4");
    // Red for a second, then blue; one keyframe, at the start, as screen recordings may have.
    make(
        &video,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x36:r=10:d=1",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x36:r=10:d=3",
            "-filter_complex",
            "[0][1]concat=n=2:v=1:a=0",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "1000",
            "-sc_threshold",
            "0",
        ],
    );
    // Decoding every frame up to the moment would show blue, slowly on a long recording.
    let jpeg = media::frame(&ffmpeg_exe(), &video, 2.5, 64).unwrap();
    let picture = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    let [r, g, b] = picture.get_pixel(32, 18).0;
    assert!(r > 150 && g < 100 && b < 100, "{r} {g} {b}");
}

#[test]
fn a_trim_that_starts_past_the_end_is_refused() {
    let folder = Folder::new("trim-past-end");
    let song = folder.0.join("Şarkı.wav");
    make(&song, &["-f", "lavfi", "-i", "sine=d=2"]);
    let mp3 = preset::defaults()
        .unwrap()
        .into_iter()
        .find(|p| p.output == OutputType::Mp3)
        .unwrap();
    let result = job::convert(
        &ffmpeg_exe(),
        &mp3,
        &song,
        &[folder.0.join("Şarkı.mp3")],
        HwAccel::Off,
        Some(ffmpeg::Trim {
            start: 5.0,
            length: 1.0,
        }),
        &AtomicBool::new(false),
        |_, _| {},
    );
    assert!(
        matches!(result, Err(morvio_core::Error::InvalidSetting { .. })),
        "{result:?}"
    );
}

#[test]
fn a_playback_copy_of_an_avi_is_h264_at_most_720_tall() {
    let folder = Folder::new("playback-avi");
    let avi = folder.0.join("Tatil çiçek.avi");
    make(
        &avi,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=1920x1080:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "mp3",
        ],
    );
    let copy = folder.0.join("1.mp4");
    let mut fractions = Vec::new();
    media::playback_copy(
        &ffmpeg_exe(),
        &avi,
        &copy,
        false,
        &AtomicBool::new(false),
        |f| fractions.push(f),
    )
    .unwrap();
    let facts = media::facts(&ffmpeg_exe(), &copy).unwrap();
    assert_eq!(facts.video_codec.as_deref(), Some("h264"));
    assert_eq!(facts.audio_codec.as_deref(), Some("aac"));
    assert_eq!(facts.height, Some(720));
    assert_eq!(fractions.last(), Some(&1.0));
}

#[test]
fn a_playback_copy_of_sound_is_aac() {
    let folder = Folder::new("playback-sound");
    let wav = folder.0.join("Şarkı.wav");
    make(&wav, &["-f", "lavfi", "-i", "sine=d=1"]);
    let copy = folder.0.join("1.m4a");
    media::playback_copy(
        &ffmpeg_exe(),
        &wav,
        &copy,
        true,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let facts = media::facts(&ffmpeg_exe(), &copy).unwrap();
    assert_eq!(facts.audio_codec.as_deref(), Some("aac"));
    assert_eq!(facts.video_codec, None);
}

#[test]
fn a_cancelled_playback_copy_fails_as_cancelled_and_leaves_nothing() {
    let folder = Folder::new("playback-cancel");
    let wav = folder.0.join("song.wav");
    make(&wav, &["-f", "lavfi", "-i", "sine=d=5"]);
    let copy = folder.0.join("1.m4a");
    let result = media::playback_copy(
        &ffmpeg_exe(),
        &wav,
        &copy,
        true,
        &AtomicBool::new(true),
        |_| {},
    );
    assert!(
        matches!(result, Err(morvio_core::Error::Cancelled)),
        "{result:?}"
    );
    assert!(!copy.exists());
}
