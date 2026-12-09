//! Shared plumbing for every crate and tool of the runner (T2's Daddy, [`PRODUCT`]).
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.

pub mod config;
pub mod i18n;
pub mod logging;
pub mod pad;
pub mod policy;
pub mod switch;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};

/// The program's name as the player sees it (the menu's head, the window, the console).
macro_rules! product_name {
    () => {
        "T2's Daddy"
    };
}
/// This build's version as the player sees it.
macro_rules! product_version {
    () => {
        "1.2.3-t2.5"
    };
}

/// The program's name and this build's version, in one place: "T2's Daddy 1.2.3-t2.5".
pub const PRODUCT: &str = concat!(product_name!(), " ", product_version!());
/// [`PRODUCT`]'s name: "T2's Daddy".
pub const PRODUCT_NAME: &str = product_name!();
/// [`PRODUCT`]'s version: "1.2.3-t2.5".
pub const PRODUCT_VERSION: &str = product_version!();
/// The program's file, in the install's `bin` folder (it was `larp.exe` before 1.2.3-t2.2).
pub const EXE_NAME: &str = "T2sDaddy.exe";

/// This program's file name as Windows started it ([`EXE_NAME`] when it cannot be read).
pub fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| EXE_NAME.to_owned())
}

/// Native ultrawide output selected and verified by the runner before GPU startup.
pub static NATIVE_OUTPUT: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
