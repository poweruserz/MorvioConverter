"""Runs `morvio convert` with every default preset, and each sample format with at least one preset.

Usage: python tools/e2e_presets.py path/to/morvio
Needs ffmpeg on PATH, Pillow, and optionally pillow-heif for a .heic sample
(pip install pillow pillow-heif). Set MORVIO_PDFIUM to the pdfium library for PDF presets.

Samples are generated small, in a temporary folder. Camera raw, .xcf, .ape and Bink samples
cannot be generated here and are reported as not covered; Office inputs are not supported yet.
Linux's ffmpeg 8.0 cannot read .heic yet, so it is left out there.
Exits with 1 if a conversion fails or a preset could not be run at all.
"""

import shutil
import struct
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PRESETS = tomllib.loads((ROOT / "crates/morvio-core/presets/default.toml").read_text("utf-8"))["preset"]
OFFICE = {"doc", "docx", "odp", "ods", "odt", "ppt", "pptx", "xls", "xlsx"}

VIDEO = ["-f", "lavfi", "-i", "testsrc=duration=1:size=128x96:rate=25", "-f", "lavfi", "-i", "sine=duration=1"]
AUDIO = ["-f", "lavfi", "-i", "sine=duration=1"]
STILL = ["-f", "lavfi", "-i", "testsrc=duration=1:size=96x64:rate=1", "-frames:v", "1"]
FFMPEG_SAMPLES = {
    **{ext: VIDEO for ext in ["mov", "mp4", "m4v", "mkv", "avi", "webm", "flv", "wmv", "mpg", "mpeg", "ts", "ogv", "3gp", "3gpp", "vob", "rm"]},
    **{ext: AUDIO for ext in ["wav", "mp3", "flac", "ogg", "oga", "opus", "aac", "m4a", "m4b", "wma", "aiff"]},
    **{ext: STILL for ext in ["png", "jpg", "bmp", "tga", "tif", "webp", "exr", "avif", "ico"]},
    "gif": ["-f", "lavfi", "-i", "testsrc=duration=1:size=96x64:rate=5"],
}
FORMAT = {"3gpp": "3gp", "m4b": "ipod", "oga": "ogg", "mpeg": "mpeg", "vob": "vob", "aiff": "aiff"}
# 3gp's default audio encoder (AMR) is missing from many ffmpeg builds.
CODECS = {"3gp": ["-c:v", "mpeg4", "-c:a", "aac"], "3gpp": ["-c:v", "mpeg4", "-c:a", "aac"]}


def ffmpeg(*args: str) -> bool:
    return subprocess.run(["ffmpeg", "-v", "error", "-y", *args], capture_output=True).returncode == 0


def ffmpeg_version() -> tuple[int, int] | None:
    word = subprocess.run(["ffmpeg", "-version"], capture_output=True, text=True).stdout.split()[2]
    digits = "".join(c if c.isdigit() else " " for c in word.removeprefix("n")).split()
    return (int(digits[0]), int(digits[1]) if len(digits) > 1 else 0) if word[:1] != "N" and digits else None


def write_psd(path: Path, image) -> None:
    """A flattened 8-bit RGB Photoshop file with raw image data."""
    rgb = image.convert("RGB")
    header = b"8BPS" + struct.pack(">H6xHIIHH", 1, 3, rgb.height, rgb.width, 8, 3)
    planes = b"".join(band.tobytes() for band in rgb.split())
    path.write_bytes(header + struct.pack(">IIIH", 0, 0, 0, 0) + planes)


def make_samples(folder: Path) -> dict[str, Path]:
    samples: dict[str, Path] = {}
    for ext, args in FFMPEG_SAMPLES.items():
        path = folder / f"sample.{ext}"
        fmt = ["-f", FORMAT[ext]] if ext in FORMAT else []
        if ffmpeg(*args, *CODECS.get(ext, []), *fmt, str(path)):
            samples[ext] = path
    for copy, source in [("jpeg", "jpg"), ("jfif", "jpg"), ("tiff", "tif")]:
        if source in samples:
            samples[copy] = folder / f"sample.{copy}"
            shutil.copy(samples[source], samples[copy])

    (folder / "sample.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64">'
        '<rect width="96" height="64" fill="teal"/><circle cx="48" cy="32" r="20" fill="gold"/>'
        '<text x="4" y="60" font-size="12" font-family="sans-serif">Morvio</text></svg>',
        "utf-8",
    )
    samples["svg"] = folder / "sample.svg"

    from PIL import Image

    image = Image.open(samples["png"]).convert("RGBA")
    for ext, save in [
        ("dds", lambda p: image.save(p)),
        ("pdf", lambda p: image.convert("RGB").save(p, save_all=True, append_images=[image.convert("RGB").rotate(90, expand=True)])),
        ("psd", lambda p: write_psd(p, image)),
    ]:
        path = folder / f"sample.{ext}"
        save(path)
        samples[ext] = path
    try:
        import pillow_heif

        pillow_heif.register_heif_opener()
        image.convert("RGB").save(folder / "sample.heic")
        samples["heic"] = folder / "sample.heic"
    except ImportError:
        pass
    version = ffmpeg_version()
    if "heic" in samples and version is not None and version < (8, 1):
        print(f"ffmpeg {version[0]}.{version[1]} cannot read .heic (needs 8.1), leaving it out")
        del samples["heic"]
    return samples


def convert(morvio: str, preset: str, sample: Path) -> str | None:
    """Converts `sample`; returns an error, or None if every output is a non-empty file.

    Outputs are read from morvio's `input -> output, output` line, since some presets write to
    the user's Videos or Music folder; they are deleted afterwards, with any folder the run created.
    """
    start = time.time()
    result = subprocess.run([morvio, "convert", "-p", preset, str(sample)], capture_output=True, text=True, timeout=600)
    outputs = [Path(o) for line in result.stdout.splitlines() if " -> " in line for o in line.split(" -> ", 1)[1].split(", ")]
    error = None
    if result.returncode != 0:
        lines = [line.strip() for line in (result.stderr or result.stdout).splitlines()]
        lines = [line for line in lines if line and not line.startswith("Error: ")]
        error = " | ".join(lines[-3:]) or "failed"
    elif not outputs or any(not o.is_file() or o.stat().st_size == 0 for o in outputs):
        error = f"missing or empty output: {[str(o) for o in outputs]}"
    for output in outputs:
        output.unlink(missing_ok=True)
        folder = output.parent
        if folder != sample.parent and folder.is_dir() and not any(folder.iterdir()) and folder.stat().st_ctime >= start:
            folder.rmdir()
    return error


def main() -> int:
    morvio = str(Path(sys.argv[1]).resolve())
    if not Path(morvio).exists() and Path(morvio + ".exe").exists():
        morvio += ".exe"
    folder = Path(tempfile.mkdtemp(prefix="morvio-e2e-"))
    try:
        samples = make_samples(folder)
        runs: list[tuple[str, str]] = []
        covered: set[str] = set()
        failures: list[str] = []
        for preset in PRESETS:
            usable = [ext for ext in preset["inputs"] if ext in samples and ext not in OFFICE]
            if not usable:
                failures.append(f"{preset['name']}: no sample for any of its inputs")
                continue
            ext = next((e for e in usable if e not in covered), usable[0])
            covered.add(ext)
            runs.append((preset["name"], ext))
        for ext in samples:
            preset = next((p["name"] for p in PRESETS if ext in p["inputs"]), None)
            if ext not in covered and preset:
                covered.add(ext)
                runs.append((preset, ext))

        for preset, ext in runs:
            start = time.monotonic()
            error = convert(morvio, preset, samples[ext])
            status = "ok  " if error is None else "FAIL"
            print(f"{status} {preset} <- .{ext} ({time.monotonic() - start:.1f}s){'' if error is None else ': ' + error}")
            if error is not None:
                failures.append(f"{preset} <- .{ext}: {error}")

        inputs = {ext for p in PRESETS for ext in p["inputs"]}
        print(f"\n{len(runs)} conversions, {len(PRESETS)} presets.")
        print("Inputs not covered:", ", ".join(sorted(inputs - covered)) or "none")
        if failures:
            print("\nFailures:\n" + "\n".join(failures))
            return 1
        return 0
    finally:
        shutil.rmtree(folder, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
