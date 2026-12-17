//! Windows virtual-key codes: how the shortcuts store their keys, and the keys the shared code
//! presses or checks. On Linux, linux/x11.rs and linux/evdev.rs translate them.

pub const LBUTTON: u16 = 0x01;
pub const RBUTTON: u16 = 0x02;
pub const SHIFT: u16 = 0x10;
pub const CONTROL: u16 = 0x11;
pub const MENU: u16 = 0x12;
pub const RETURN: u16 = 0x0D;
pub const C: u16 = 0x43;
pub const V: u16 = 0x56;
