//! Image and PDF conversions. Port of the C# app's `ConversionJob_ImageMagick`: the same scale,
//! rotation, size limits and quality, with image, resvg, rawler, dds and pdfium in place of ImageMagick.
//! Formats none of these read (heic, avif, psd) are decoded by ffmpeg in [`crate::job`].

use std::fs::File;
use std::io::{BufReader, BufWriter, Cursor, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use image::codecs::avif::AvifEncoder;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageReader, RgbaImage};
use pdfium_render::prelude::{
    PdfPageImageObject, PdfPageObjectsCommon, PdfPagePaperSize, PdfPoints, PdfRenderConfig, Pdfium,
};

use crate::preset::Settings;
use crate::{Error, OutputType};

/// The C# app renders PDF pages, and writes images into PDFs, at this resolution.
const PDF_DPI: f32 = 200.0;

/// The C# app's image inputs: files read as one still image.
pub const IMAGE_INPUTS: [&str; 21] = [
    "arw", "avif", "bmp", "cr2", "dds", "dng", "exr", "heic", "ico", "jfif", "jpg", "jpeg", "nef",
    "png", "psd", "raf", "svg", "tga", "tif", "tiff", "webp",
];

/// Inputs ffmpeg decodes for us; heic needs ffmpeg 8.1 or newer.
pub const FFMPEG_DECODED: [&str; 4] = ["avif", "heic", "heif", "psd"];

pub(crate) const CAMERA_RAW: [&str; 5] = ["arw", "cr2", "dng", "nef", "raf"];

/// The image crate's default allocation limit, applied to sizes read from DDS and SVG headers too.
const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// Reads `input` (lowercase extension `ext`) as one image, turned upright as its metadata says.
pub fn decode(input: &Path, ext: &str) -> Result<DynamicImage, Error> {
    match ext {
        "svg" => render_svg(input),
        "dds" => decode_dds(input),
        raw if CAMERA_RAW.contains(&raw) => decode_raw(input),
        _ => {
            let mut decoder = ImageReader::open(input)?
                .with_guessed_format()?
                .into_decoder()?;
            let orientation = decoder.orientation()?;
            let mut img = DynamicImage::from_decoder(decoder)?;
            img.apply_orientation(orientation);
            Ok(img)
        }
    }
}

fn render_svg(input: &Path) -> Result<DynamicImage, Error> {
    let mut options = resvg::usvg::Options {
        resources_dir: input.parent().map(Path::to_path_buf),
        ..Default::default()
    };
    options.fontdb_mut().load_system_fonts();
    // Only images in the SVG's folder or below: an absolute or `..` path would copy any image on
    // the disk into the output, and on Windows a `\\server\share` path sends the user's credentials.
    let read_file = resvg::usvg::ImageHrefResolver::default_string_resolver();
    options.image_href_resolver.resolve_string = Box::new(move |href, options| {
        Path::new(href)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            .then(|| read_file(href, options))
            .flatten()
    });
    let tree =
        resvg::usvg::Tree::from_data(&std::fs::read(input)?, &options).map_err(decode_error)?;
    let size = tree.size().to_int_size();
    check_size(size.width(), size.height())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| Error::Decode("the SVG has no size".to_owned()))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );
    rgba(size.width(), size.height(), pixmap.take_demultiplied())
}

fn decode_dds(input: &Path) -> Result<DynamicImage, Error> {
    let mut decoder =
        dds::Decoder::new(BufReader::new(File::open(input)?)).map_err(decode_error)?;
    let size = decoder.main_size();
    check_size(size.width, size.height)?;
    let mut data = vec![0_u8; usize::try_from(size.pixels() * 4).map_err(decode_error)?];
    let view = dds::ImageViewMut::new(&mut data, size, dds::ColorFormat::RGBA_U8)
        .ok_or_else(|| Error::Decode("invalid DDS size".to_owned()))?;
    decoder.read_surface(view).map_err(decode_error)?;
    rgba(size.width, size.height, data)
}

fn decode_raw(input: &Path) -> Result<DynamicImage, Error> {
    let source = rawler::rawsource::RawSource::new(input)?;
    let decoder = rawler::get_decoder(&source).map_err(decode_error)?;
    let params = rawler::decoders::RawDecodeParams::default();
    let raw = decoder
        .raw_image(&source, &params, false)
        .map_err(decode_error)?;
    let mut img = rawler::imgop::develop::RawDevelop::default()
        .develop_intermediate(&raw)
        .map_err(decode_error)?
        .to_dynamic_image()
        .ok_or_else(|| Error::Decode("invalid camera raw size".to_owned()))?;
    // rawler 0.8 leaves RawImage::orientation at Normal; the camera's value is in the EXIF data.
    let orientation = decoder
        .raw_metadata(&source, &params)
        .ok()
        .and_then(|metadata| metadata.exif.orientation)
        .and_then(|o| u8::try_from(o).ok())
        .and_then(Orientation::from_exif);
    if let Some(orientation) = orientation {
        img.apply_orientation(orientation);
    }
    Ok(img)
}

/// Refuses an image whose RGBA pixels would take more than [`MAX_IMAGE_BYTES`].
fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if u64::from(width) * u64::from(height) > MAX_IMAGE_BYTES / 4 {
        return Err(Error::Decode(format!(
            "{width} x {height} pixels is too large"
        )));
    }
    Ok(())
}

fn rgba(width: u32, height: u32, data: Vec<u8>) -> Result<DynamicImage, Error> {
    RgbaImage::from_raw(width, height, data)
        .map(DynamicImage::from)
        .ok_or_else(|| Error::Decode("image data does not match its size".to_owned()))
}

/// Applies the preset's scale (unless `scale` is false: PDF pages are scaled when rendered),
/// rotation and size limits, in the C# app's order.
pub fn process(mut img: DynamicImage, s: &Settings, scale: bool) -> Result<DynamicImage, Error> {
    // A zero scale means the setting is not set (the output type does not use it).
    if scale && s.image_scale > 0.0 && (s.image_scale - 1.0).abs() >= 0.005 {
        let scaled = |n: u32| ((n as f32 * s.image_scale).round() as u32).max(1);
        img = img.resize_exact(
            scaled(img.width()),
            scaled(img.height()),
            FilterType::CatmullRom,
        );
    }

    img = rotate(img, s.image_rotation)?;

    if s.image_clamp_size_power_of2 {
        let reference = img.width().min(img.height());
        let mut size = 2;
        while size * 2 <= reference {
            size *= 2;
        }
        // Fits in a size x size square, keeping the aspect ratio, like ImageMagick's Scale(w, h).
        img = img.resize(size, size, FilterType::CatmullRom);
    }

    let max = u32::try_from(s.image_maximum_size).unwrap_or(0);
    if max > 0 && (img.width() > max || img.height() > max) {
        img = img.resize(max, max, FilterType::CatmullRom);
    }
    Ok(img)
}

/// Positive angles turn counter-clockwise, as in the C# app.
fn rotate(img: DynamicImage, degrees: f32) -> Result<DynamicImage, Error> {
    let turn = degrees.rem_euclid(360.0);
    let near = |angle: f32| (turn - angle).abs() < 0.05;
    Ok(if near(0.0) || near(360.0) {
        img
    } else if near(90.0) {
        img.rotate270()
    } else if near(180.0) {
        img.rotate180()
    } else if near(270.0) {
        img.rotate90()
    } else {
        // shortcut: quarter turns only (all the default presets use), add free angles when a preset needs them.
        return Err(Error::NotSupportedYet(format!(
            "rotating images by {degrees} degrees is not supported yet"
        )));
    })
}

/// Writes `img` to a new file `path` as `output` (jpg, png, webp, avif or ico); `quality` is 1 to 100.
pub fn encode(
    img: &DynamicImage,
    output: OutputType,
    quality: i32,
    path: &Path,
) -> Result<(), Error> {
    let quality = u8::try_from(quality.clamp(1, 100)).unwrap_or(100);
    let mut file = BufWriter::new(File::create_new(path)?);
    match output {
        OutputType::Jpg => img
            .to_rgb8()
            .write_with_encoder(JpegEncoder::new_with_quality(&mut file, quality))?,
        OutputType::Png => img.write_with_encoder(PngEncoder::new_with_quality(
            &mut file,
            CompressionType::Best,
            PngFilter::Adaptive,
        ))?,
        OutputType::Avif => DynamicImage::from(img.to_rgba8())
            .write_with_encoder(AvifEncoder::new_with_speed_quality(&mut file, 6, quality))?,
        OutputType::Webp => {
            let pixels = img.to_rgba8();
            let data = webp::Encoder::from_rgba(&pixels, pixels.width(), pixels.height())
                .encode(f32::from(quality));
            file.write_all(&data)?;
        }
        OutputType::Ico => {
            let pixels = img.to_rgba8();
            let frame = IcoFrame::as_png(
                pixels.as_raw(),
                pixels.width(),
                pixels.height(),
                ExtendedColorType::Rgba8,
            )?;
            IcoEncoder::new(&mut file).encode_images(&[frame])?;
        }
        other => {
            return Err(Error::NotSupportedYet(format!(
                "{} is not an image output",
                other.extension()
            )));
        }
    }
    file.flush()?;
    Ok(())
}

/// The number of pages of a PDF.
pub fn pdf_page_count(input: &Path) -> Result<usize, Error> {
    let document = pdfium()?
        .load_pdf_from_file(input, None)
        .map_err(pdf_error)?;
    Ok(usize::try_from(document.pages().len()).unwrap_or(0))
}

/// The first page of a PDF, rendered `width` pixels wide.
pub fn pdf_first_page(input: &Path, width: u32) -> Result<DynamicImage, Error> {
    let document = pdfium()?
        .load_pdf_from_file(input, None)
        .map_err(pdf_error)?;
    let page = document.pages().first().map_err(pdf_error)?;
    let config = PdfRenderConfig::new().set_target_width(i32::try_from(width).unwrap_or(i32::MAX));
    page.render_with_config(&config)
        .and_then(|bitmap| bitmap.as_image())
        .map_err(pdf_error)
}

/// Renders each page of a PDF at 200 dpi times `scale` and hands it to `on_page` with its index.
pub fn pdf_pages(
    input: &Path,
    scale: f32,
    mut on_page: impl FnMut(usize, DynamicImage) -> Result<(), Error>,
) -> Result<(), Error> {
    let document = pdfium()?
        .load_pdf_from_file(input, None)
        .map_err(pdf_error)?;
    let config = PdfRenderConfig::new().scale_page_by_factor(PDF_DPI * scale / 72.0);
    for (index, page) in document.pages().iter().enumerate() {
        let img = page
            .render_with_config(&config)
            .and_then(|bitmap| bitmap.as_image())
            .map_err(pdf_error)?;
        on_page(index, img)?;
    }
    Ok(())
}

/// Writes `img` to `path` as a one-page PDF; the page is the image at 200 dpi.
/// With `as_jpeg` the image is stored JPEG-compressed, else losslessly.
pub fn write_pdf(img: &DynamicImage, path: &Path, as_jpeg: bool) -> Result<(), Error> {
    let pdfium = pdfium()?;
    let mut document = pdfium.create_new_pdf().map_err(pdf_error)?;
    let width = PdfPoints::from_inches(img.width() as f32 / PDF_DPI);
    let height = PdfPoints::from_inches(img.height() as f32 / PDF_DPI);
    let jpeg = if as_jpeg {
        let mut data = Cursor::new(Vec::new());
        // shortcut: quality 90, where ImageMagick reuses the source's estimated quality.
        JpegEncoder::new_with_quality(&mut data, 90).encode_image(&img.to_rgb8())?;
        data.set_position(0);
        let mut object =
            PdfPageImageObject::new_from_jpeg_reader(&document, data).map_err(pdf_error)?;
        object.scale(width.value, height.value).map_err(pdf_error)?;
        Some(object)
    } else {
        None
    };
    let mut page = document
        .pages_mut()
        .create_page_at_end(PdfPagePaperSize::new_custom(width, height))
        .map_err(pdf_error)?;
    match jpeg {
        Some(object) => {
            page.objects_mut()
                .add_image_object(object)
                .map_err(pdf_error)?;
        }
        None => {
            page.objects_mut()
                .create_image_object(
                    PdfPoints::ZERO,
                    PdfPoints::ZERO,
                    img,
                    Some(width),
                    Some(height),
                )
                .map_err(pdf_error)?;
        }
    }
    if path.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            path.display().to_string(),
        )
        .into());
    }
    document.save_to_file(path).map_err(pdf_error)
}

/// The pdfium library, loaded once: `$MORVIO_PDFIUM`, else next to this executable, else the system's.
fn pdfium() -> Result<&'static Pdfium, Error> {
    static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();
    PDFIUM
        .get_or_init(|| {
            let beside_exe = std::env::current_exe()
                .ok()
                .and_then(|exe| {
                    exe.parent()
                        .map(Pdfium::pdfium_platform_library_name_at_path)
                })
                .filter(|library| library.is_file());
            let library = std::env::var_os("MORVIO_PDFIUM")
                .map(PathBuf::from)
                .or(beside_exe);
            match library {
                Some(path) => Pdfium::bind_to_library(path),
                None => Pdfium::bind_to_system_library(),
            }
            .map(Pdfium::new)
            .map_err(|e| {
                format!(
                    "cannot load the pdfium library ({e}); put it next to morvio or set MORVIO_PDFIUM to its path"
                )
            })
        })
        .as_ref()
        .map_err(|e| Error::Pdf(e.clone()))
}

fn decode_error(e: impl std::fmt::Display) -> Error {
    Error::Decode(e.to_string())
}

fn pdf_error(e: impl std::fmt::Display) -> Error {
    Error::Pdf(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_reads_images_only_from_its_own_folder() {
        let dir = std::env::temp_dir().join(format!("morvio-svg-test-{}", std::process::id()));
        let svg_dir = dir.join("svg");
        std::fs::create_dir_all(&svg_dir).unwrap();
        let red = RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        red.save(dir.join("outside.png")).unwrap();
        red.save(svg_dir.join("inside.png")).unwrap();
        let outside = dir.join("outside.png").to_str().unwrap().to_owned();

        let center_pixel = |href: &str| {
            let svg = svg_dir.join("test.svg");
            std::fs::write(
                &svg,
                format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image href="{href}" width="4" height="4"/></svg>"#),
            )
            .unwrap();
            render_svg(&svg).unwrap().to_rgba8().get_pixel(2, 2).0
        };
        let pixels = ["inside.png", "../outside.png", outside.as_str()].map(center_pixel);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pixels, [[255, 0, 0, 255], [0, 0, 0, 0], [0, 0, 0, 0]]);
    }

    #[test]
    fn a_huge_size_in_an_svg_header_is_refused_before_allocating() {
        let dir = std::env::temp_dir().join(format!("morvio-svg-huge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("huge.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"/>"#,
        )
        .unwrap();
        let result = render_svg(&svg);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(result, Err(Error::Decode(_))));
    }

    fn sized(width: u32, height: u32) -> DynamicImage {
        DynamicImage::new_rgba8(width, height)
    }

    fn dims(img: &DynamicImage) -> (u32, u32) {
        (img.width(), img.height())
    }

    #[test]
    fn scale_rotation_and_limits_follow_the_csharp_app() {
        let s = |scale: f32, rotation: f32, clamp: bool, max: i32| Settings {
            image_scale: scale,
            image_rotation: rotation,
            image_clamp_size_power_of2: clamp,
            image_maximum_size: max,
            ..Settings::default()
        };
        let cases = [
            (s(0.25, 0.0, false, 0), true, (100, 50)),
            (s(0.25, 0.0, false, 0), false, (400, 200)),
            (s(1.0, 90.0, false, 0), true, (200, 400)),
            (s(1.0, 0.0, true, 0), true, (128, 64)),
            (s(1.0, 0.0, false, 100), true, (100, 50)),
            (s(0.0, 0.0, false, 0), true, (400, 200)),
        ];
        let actual: Vec<(u32, u32)> = cases
            .iter()
            .map(|(settings, scale, _)| dims(&process(sized(400, 200), settings, *scale).unwrap()))
            .collect();
        let expected: Vec<(u32, u32)> = cases.iter().map(|case| case.2).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn positive_rotation_turns_counter_clockwise() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(1, 0, image::Rgba([255, 0, 0, 255]));
        // The right-hand pixel ends up on top after a quarter turn to the left.
        let turned = rotate(DynamicImage::from(img), 90.0).unwrap().to_rgba8();
        assert_eq!(turned.get_pixel(0, 0).0, [255, 0, 0, 255]);
    }
}
