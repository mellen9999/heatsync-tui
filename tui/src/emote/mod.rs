//! emote rendering: decode frames, cache, and draw into reserved cells across
//! the terminal-graphics tier ladder (native / sixel / half-block / text).

pub mod blit;
pub mod da1;
pub mod decode;
pub mod fb;
#[cfg(target_os = "linux")]
pub mod fbcells;
#[cfg(target_os = "linux")]
pub mod fbdev;
#[cfg(target_os = "linux")]
pub mod fbload;
#[cfg(target_os = "linux")]
pub mod fbmeter;
#[cfg(target_os = "linux")]
pub mod fbpack;
#[cfg(target_os = "linux")]
pub mod fbpaint;
#[cfg(target_os = "linux")]
pub mod fbstage;
#[cfg(target_os = "linux")]
pub mod fbvis;
pub mod fx;
pub mod kittycells;
pub mod render;
pub mod switch;
pub mod tmuxpass;
