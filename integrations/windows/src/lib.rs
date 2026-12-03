//! Morvio Converter's entry in Explorer's right-click menu. Explorer loads this DLL; it lists the
//! user's recipes for the selected files and starts `morvio-app --preset NAME FILE...` next to it.
//! It never converts anything itself.

pub mod launch;
pub mod menu;
pub mod recipes;
pub mod registration;

#[cfg(windows)]
mod com;
