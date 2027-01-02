//! emote rendering: decode frames, cache, and draw into reserved cells across
//! the terminal-graphics tier ladder (kitty / sixel / iterm2 / the linux console framebuffer / text names).

pub mod blit;
mod build;
pub mod da1;
pub mod decode;
mod detect;
#[cfg(target_os = "linux")]
pub mod emojifind;
#[cfg(target_os = "linux")]
pub mod emojifont;
pub mod emojikey;
pub(crate) mod emojilayer;
pub mod fb;
#[cfg(target_os = "linux")]
pub mod fbcells;
#[cfg(target_os = "linux")]
pub mod fbdev;
#[cfg(target_os = "linux")]
pub mod fbemoji;
#[cfg(target_os = "linux")]
pub mod fbload;
#[cfg(target_os = "linux")]
pub mod fbmeter;
#[cfg(target_os = "linux")]
pub mod fbmpv;
#[cfg(target_os = "linux")]
pub mod fbpack;
#[cfg(target_os = "linux")]
pub mod fbpaint;
#[cfg(target_os = "linux")]
pub mod fbstage;
#[cfg(target_os = "linux")]
pub mod fbvideo;
#[cfg(target_os = "linux")]
pub mod fbvis;
pub mod fx;
#[cfg(target_os = "linux")]
pub mod hsmark;
pub mod kittycells;
pub mod lastrow;
pub(crate) mod logo;
mod native;
mod pixels;
pub(crate) mod plate;
pub mod render;
pub mod retry;
pub(crate) mod stillkey;
mod stillpic;
pub mod switch;
pub mod tmuxpass;
mod wrap;
