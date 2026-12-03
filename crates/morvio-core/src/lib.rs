//! Morvio Converter engine: conversion presets, the ffmpeg arguments each preset builds,
//! and running a conversion job.
//!
//! The ffmpeg arguments are a port of the C# app's `ConversionJob_FFMPEG`; the golden test
//! (`tests/golden.rs`) checks them against the commands that app builds for every default preset.

mod error;
pub mod estimate;
pub mod ffmpeg;
pub mod fit;
pub mod images;
pub mod import;
pub mod job;
pub mod media;
pub mod output_path;
pub mod preset;
pub mod queue;

pub use error::Error;
pub use preset::{OutputType, Preset};
