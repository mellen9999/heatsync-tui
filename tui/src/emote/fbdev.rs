//! the linux framebuffer device: open `/dev/fb0`, read its geometry with two
//! ioctls, read and write the pixels at byte offsets. the same calls the
//! kernel's `fbdev` docs describe — a direct libc binding instead of a crate.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;

/// `struct fb_bitfield` (linux/fb.h).
#[repr(C)]
#[derive(Clone, Debug, Default)]
pub struct Bitfield {
    pub offset: u32,
    pub length: u32,
    pub msb_right: u32,
}

/// `struct fb_var_screeninfo` (linux/fb.h).
#[repr(C)]
#[derive(Clone, Debug, Default)]
pub struct VarScreeninfo {
    pub xres: u32,
    pub yres: u32,
    pub xres_virtual: u32,
    pub yres_virtual: u32,
    pub xoffset: u32,
    pub yoffset: u32,
    pub bits_per_pixel: u32,
    pub grayscale: u32,
    pub red: Bitfield,
    pub green: Bitfield,
    pub blue: Bitfield,
    pub transp: Bitfield,
    pub nonstd: u32,
    pub activate: u32,
    pub height: u32,
    pub width: u32,
    pub accel_flags: u32,
    pub pixclock: u32,
    pub left_margin: u32,
    pub right_margin: u32,
    pub upper_margin: u32,
    pub lower_margin: u32,
    pub hsync_len: u32,
    pub vsync_len: u32,
    pub sync: u32,
    pub vmode: u32,
    pub rotate: u32,
    pub colorspace: u32,
    pub reserved: [u32; 4],
}

/// `struct fb_fix_screeninfo` (linux/fb.h).
#[repr(C)]
#[derive(Clone, Debug, Default)]
pub struct FixScreeninfo {
    pub id: [u8; 16],
    pub smem_start: usize,
    pub smem_len: u32,
    pub fb_type: u32,
    pub type_aux: u32,
    pub visual: u32,
    pub xpanstep: u16,
    pub ypanstep: u16,
    pub ywrapstep: u16,
    pub line_length: u32,
    pub mmio_start: usize,
    pub mmio_len: u32,
    pub accel: u32,
    pub capabilities: u16,
    pub reserved: [u16; 2],
}

/// the pixels, as bytes at an offset. the console is written with `pwrite`, never
/// through a mapping: on drm fbdev emulation a mapped write is flushed to the
/// screen by deferred io up to 50 ms later, while a `write` damages at once.
/// a trait so tests paint into memory.
pub trait Dev: Send + Sync {
    fn write_at(&self, buf: &[u8], off: u64) -> io::Result<()>;
    fn read_at(&self, buf: &mut [u8], off: u64) -> io::Result<()>;
}

pub struct Framebuffer {
    device: File,
    pub var_screen_info: VarScreeninfo,
    pub fix_screen_info: FixScreeninfo,
}

impl Dev for Framebuffer {
    fn write_at(&self, buf: &[u8], off: u64) -> io::Result<()> {
        self.device.write_all_at(buf, off)
    }

    fn read_at(&self, buf: &mut [u8], off: u64) -> io::Result<()> {
        self.device.read_exact_at(buf, off)
    }
}

fn ioctl_get<T: Default>(dev: &File, req: libc::c_ulong) -> io::Result<T> {
    let mut out = T::default();
    // SAFETY: `out` is a repr(C) mirror of the struct the request fills, owned here
    let r = unsafe { libc::ioctl(dev.as_raw_fd(), req as _, &mut out as *mut T) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(out)
    }
}

impl Framebuffer {
    pub fn new(path: impl AsRef<Path>) -> io::Result<Framebuffer> {
        let device = OpenOptions::new().read(true).write(true).open(path)?;
        let var_screen_info: VarScreeninfo = ioctl_get(&device, FBIOGET_VSCREENINFO)?;
        let fix_screen_info: FixScreeninfo = ioctl_get(&device, FBIOGET_FSCREENINFO)?;
        let len = fix_screen_info.line_length as usize * var_screen_info.yres_virtual as usize;
        if len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty framebuffer",
            ));
        }
        Ok(Framebuffer {
            device,
            var_screen_info,
            fix_screen_info,
        })
    }

    /// the device's size in bytes (what a mapping of it would span).
    pub fn size(&self) -> usize {
        self.fix_screen_info.line_length as usize * self.var_screen_info.yres_virtual as usize
    }
}

/// pixels in memory, for tests.
#[cfg(test)]
pub(crate) struct MemDev(pub std::sync::Mutex<Vec<u8>>);

#[cfg(test)]
impl MemDev {
    pub fn new(len: usize) -> MemDev {
        MemDev(std::sync::Mutex::new(vec![0; len]))
    }
}

#[cfg(test)]
impl Dev for MemDev {
    fn write_at(&self, buf: &[u8], off: u64) -> io::Result<()> {
        let mut m = self.0.lock().unwrap();
        let off = off as usize;
        m[off..off + buf.len()].copy_from_slice(buf);
        Ok(())
    }

    fn read_at(&self, buf: &mut [u8], off: u64) -> io::Result<()> {
        let m = self.0.lock().unwrap();
        let off = off as usize;
        buf.copy_from_slice(&m[off..off + buf.len()]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the kernel ABI: sizes of linux/fb.h's structs on 64-bit linux
    #[test]
    fn structs_match_the_kernel_abi() {
        assert_eq!(std::mem::size_of::<VarScreeninfo>(), 160);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<FixScreeninfo>(), 80);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<FixScreeninfo>(), 68);
    }

    #[test]
    fn a_missing_device_is_an_error_not_a_panic() {
        assert!(Framebuffer::new("/dev/definitely-not-a-fb").is_err());
        // a regular file answers neither ioctl
        assert!(Framebuffer::new("/dev/null").is_err());
    }

    // a real device when this machine has one we may open; otherwise nothing to check
    #[test]
    fn a_real_framebuffer_reads_to_its_geometry() {
        let Ok(fb) = Framebuffer::new("/dev/fb0") else {
            return;
        };
        let (v, f) = (&fb.var_screen_info, &fb.fix_screen_info);
        assert!(v.xres > 0 && v.yres > 0 && v.bits_per_pixel >= 8);
        assert!(fb.size() >= f.line_length as usize * v.yres as usize);
        assert!(f.line_length >= v.xres * v.bits_per_pixel / 8);
        let mut px = [0u8; 1];
        fb.read_at(&mut px, 0).unwrap(); // the device is readable
    }

    #[test]
    fn the_memory_device_round_trips_at_an_offset() {
        let d = MemDev::new(16);
        d.write_at(&[1, 2, 3], 5).unwrap();
        let mut got = [0u8; 4];
        d.read_at(&mut got, 4).unwrap();
        assert_eq!(got, [0, 1, 2, 3]);
    }
}
