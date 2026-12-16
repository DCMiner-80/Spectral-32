use super::mmio::{modify32, r32, w32, RCC_AHBENR};

#[repr(u32)]
#[derive(Copy, Clone)]
pub enum Port {
    A = 0x4800_0000,
    B = 0x4800_0400,
    C = 0x4800_0800,
    D = 0x4800_0C00,
    F = 0x4800_1400,
}

const MODER: u32 = 0x00;
const OTYPER: u32 = 0x04;
const OSPEEDR: u32 = 0x08;
const PUPDR: u32 = 0x0C;
const IDR: u32 = 0x10;
const BSRR: u32 = 0x18;
const BRR: u32 = 0x28;

pub fn enable_gpio_clocks() {
    unsafe {
        modify32(RCC_AHBENR, |r| {
            r | (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 22)
        });
    }
}

pub fn make_output(port: Port, pin: u32) {
    let base = port as u32;
    let sh = pin * 2;
    unsafe {
        modify32(base + OTYPER, |r| r & !(1 << pin));
        modify32(base + OSPEEDR, |r| r | (3 << sh));
        modify32(base + PUPDR, |r| r & !(3 << sh));
        modify32(base + MODER, |r| (r & !(3 << sh)) | (1 << sh));
    }
}

pub fn make_input_pullup(port: Port, pin: u32) {
    let base = port as u32;
    let sh = pin * 2;
    unsafe {
        modify32(base + MODER, |r| r & !(3 << sh));
        modify32(base + PUPDR, |r| (r & !(3 << sh)) | (1 << sh));
    }
}

#[inline(always)]
pub fn set_high(port: Port, pin: u32) {
    unsafe {
        w32((port as u32) + BSRR, 1 << pin);
    }
}

#[inline(always)]
pub fn set_low(port: Port, pin: u32) {
    unsafe {
        w32((port as u32) + BRR, 1 << pin);
    }
}

#[inline(always)]
pub fn is_high(port: Port, pin: u32) -> bool {
    unsafe { (r32((port as u32) + IDR) & (1 << pin)) != 0 }
}

pub const LCD_CS: (Port, u32) = (Port::C, 10);
pub const LCD_DC: (Port, u32) = (Port::C, 11);
pub const LCD_WR: (Port, u32) = (Port::C, 12);
pub const LCD_RST: (Port, u32) = (Port::F, 6);
pub const LCD_BL: (Port, u32) = (Port::A, 4);
