use crate::board::gpio::{
    enable_gpio_clocks, make_input_pullup, make_output, set_high, set_low, Port,
    LCD_BL, LCD_CS, LCD_DC, LCD_RST, LCD_WR,
};
use crate::board::mmio::{delay_ms, w32};
use core::ptr::{read_volatile, write_volatile};

pub const WIDTH: u16 = 240;
pub const HEIGHT: u16 = 320;

const GPIOB_ODR: u32 = (Port::B as u32) + 0x14;
const GPIOB_BSRR: u32 = (Port::B as u32) + 0x18;

static INIT_SEQ: &[u8] = &[
    0xB2, 5, 0x05, 0x05, 0x00, 0x33, 0x33,
    0xB7, 1, 0x35,
    0xC0, 1, 0x2C,
    0xC2, 1, 0x01,
    0xC3, 1, 0x0F,
    0xC4, 1, 0x20,
    0xC6, 1, 0x11,
    0xD0, 2, 0xA4, 0xA1,
    0xE8, 1, 0x03,
    0xE9, 3, 0x09, 0x09, 0x08,
    0xBB, 1, 0x3F,
    0xE0, 14, 0xD0, 0x05, 0x09, 0x09, 0x08, 0x14, 0x28, 0x33, 0x3F, 0x07, 0x13, 0x14, 0x28, 0x30,
    0xE1, 14, 0xD0, 0x05, 0x09, 0x09, 0x08, 0x03, 0x24, 0x32, 0x32, 0x3B, 0x14, 0x13, 0x28, 0x2F,
    0x36, 1, 0xC0,
    0x3A, 1, 0x05,
    0x21, 0,
    0x29, 0,
];

pub fn pins_init() {
    enable_gpio_clocks();
    set_low(LCD_BL.0, LCD_BL.1);
    set_high(LCD_CS.0, LCD_CS.1);
    set_high(LCD_DC.0, LCD_DC.1);
    set_high(LCD_WR.0, LCD_WR.1);
    set_high(LCD_RST.0, LCD_RST.1);

    for pin in 8..16 {
        make_output(Port::B, pin);
    }
    make_output(LCD_CS.0, LCD_CS.1);
    make_output(LCD_DC.0, LCD_DC.1);
    make_output(LCD_WR.0, LCD_WR.1);
    make_output(LCD_RST.0, LCD_RST.1);
    make_output(LCD_BL.0, LCD_BL.1);

    for pin in 2..6 {
        make_input_pullup(Port::B, pin);
    }
    make_input_pullup(Port::F, 7);
    make_input_pullup(Port::D, 2);
}

#[inline(always)]
fn bus(b: u8) {
    unsafe {
        let odr = read_volatile(GPIOB_ODR as *const u16);
        write_volatile(GPIOB_ODR as *mut u16, (odr & 0x00FF) | ((b as u16) << 8));
    }
}

#[inline(always)]
pub fn wr_byte(b: u8) {
    set_low(LCD_WR.0, LCD_WR.1);
    bus(b);
    cortex_m::asm::nop();
    set_high(LCD_WR.0, LCD_WR.1);
}

pub fn cmd(c: u8) {
    set_low(LCD_CS.0, LCD_CS.1);
    set_low(LCD_DC.0, LCD_DC.1);
    wr_byte(c);
    set_high(LCD_CS.0, LCD_CS.1);
}

pub fn data(d: u8) {
    set_low(LCD_CS.0, LCD_CS.1);
    set_high(LCD_DC.0, LCD_DC.1);
    wr_byte(d);
    set_high(LCD_CS.0, LCD_CS.1);
}

pub fn data16(d: u16) {
    data((d >> 8) as u8);
    data((d & 0xFF) as u8);
}

pub fn init() {
    set_high(LCD_RST.0, LCD_RST.1);
    delay_ms(5);
    set_low(LCD_RST.0, LCD_RST.1);
    delay_ms(15);
    set_high(LCD_RST.0, LCD_RST.1);
    delay_ms(150);

    cmd(0x11);
    delay_ms(150);

    let mut i = 0;
    while i < INIT_SEQ.len() {
        let c = INIT_SEQ[i];
        let mut n = INIT_SEQ[i + 1];
        i += 2;
        cmd(c);
        while n > 0 {
            data(INIT_SEQ[i]);
            i += 1;
            n -= 1;
        }
    }

    unsafe {
        w32(GPIOB_BSRR, 0xF000);
    }
}

pub fn set_backlight(on: bool) {
    if on {
        set_high(LCD_BL.0, LCD_BL.1);
    } else {
        set_low(LCD_BL.0, LCD_BL.1);
    }
}

pub fn fill_rect(x: u16, y: u16, mut w: u16, mut h: u16, rgb565: u16) {
    if w == 0 || h == 0 || x >= WIDTH || y >= HEIGHT {
        return;
    }
    if x + w > WIDTH {
        w = WIDTH - x;
    }
    if y + h > HEIGHT {
        h = HEIGHT - y;
    }

    cmd(0x2A);
    data16(x);
    data16(x + w - 1);
    cmd(0x2B);
    data16(y);
    data16(y + h - 1);
    cmd(0x2C);

    set_low(LCD_CS.0, LCD_CS.1);
    set_high(LCD_DC.0, LCD_DC.1);
    let hi = (rgb565 >> 8) as u8;
    let lo = (rgb565 & 0xFF) as u8;
    let total = (w as u32) * (h as u32);
    for _ in 0..total {
        wr_byte(hi);
        wr_byte(lo);
    }
    set_high(LCD_CS.0, LCD_CS.1);

    unsafe {
        w32(GPIOB_BSRR, 0xF000);
    }
}

