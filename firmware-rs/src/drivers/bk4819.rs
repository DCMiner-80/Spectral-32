use crate::board::gpio::{is_high, make_output, set_high, set_low, Port};
use crate::board::mmio::modify32;

const RF_SCK: u32 = 13; // PC13
const RF_SDA: u32 = 14; // PC14
const RF_SCN: u32 = 15; // PC15

const RX_A: u32 = 0;    // PC0
const TX_A: u32 = 1;    // PC1 (kept low for RX safety)
const TX_B: u32 = 2;    // PC2 (kept low for RX safety)
const RX_B: u32 = 3;    // PC3
const SPK: u32 = 4;     // PC4
const TX_LAMP: u32 = 6; // PC6
const RX_LAMP: u32 = 7; // PC7

const GPIOC_MODER: u32 = (Port::C as u32) + 0x00;

static RF_INIT_SEQ: &[u8] = &[
    0x00,0x80,0x00, 0x00,0x00,0x00, 0x37,0x9d,0x1f, 0x10,0x03,0x18,
    0x11,0x03,0x3a, 0x12,0x03,0xdb, 0x13,0x03,0xde, 0x14,0x02,0x10,
    0x49,0x2a,0x32, 0x7b,0x73,0xdc, 0x17,0x78,0x29, 0x1c,0x04,0x22,
    0x1d,0x2a,0xab, 0x1e,0x4c,0x58, 0x1f,0x16,0x57, 0x3e,0x94,0xc6,
    0x73,0x66,0x81, 0x77,0x88,0xef, 0x28,0x0b,0x40, 0x29,0xaa,0x00,
    0x2a,0x66,0x00, 0x2c,0x00,0x22, 0x2f,0x98,0x90, 0x53,0x20,0x28,
    0x7e,0x30,0x3e, 0x19,0x10,0x41, 0x3a,0x9a,0x7c, 0x46,0x60,0x50,
    0x4d,0xa0,0x15, 0x4e,0x5c,0x10, 0x4f,0x2a,0x28, 0x4c,0xe5,0x20,
    0x25,0x6d,0xba, 0xff,0x00,0x00, 0x7d,0xe9,0x12, 0x48,0xb3,0xff,
    0x09,0x00,0x6f, 0x09,0x10,0x6b, 0x09,0x20,0x67, 0x09,0x30,0x62,
    0x09,0x40,0x50, 0x09,0x50,0x47, 0x09,0x60,0x3a, 0x09,0x70,0x2c,
    0x09,0x80,0x41, 0x09,0x90,0x37, 0x09,0xa0,0x25, 0x09,0xb0,0x17,
    0x09,0xc0,0xe4, 0x09,0xd0,0xcb, 0x09,0xe0,0xb5, 0x09,0xf0,0x9f,
    0x74,0xfe,0xf0, 0x44,0x8d,0x8f, 0x45,0x33,0x59,
];

#[inline(always)]
fn rf_wait() {
    for _ in 0..30 {
        cortex_m::asm::nop();
    }
}

fn rf_byte(mut b: u8) {
    for _ in 0..8 {
        set_low(Port::C, RF_SCK);
        if (b & 0x80) != 0 {
            set_high(Port::C, RF_SDA);
        } else {
            set_low(Port::C, RF_SDA);
        }
        rf_wait();
        set_high(Port::C, RF_SCK);
        rf_wait();
        b <<= 1;
    }
}

fn rf_end() {
    set_high(Port::C, RF_SCN);
    rf_wait();
    set_low(Port::C, RF_SCK);
    set_low(Port::C, RF_SDA);
}

pub fn write_reg(reg: u8, val: u16) {
    set_low(Port::C, RF_SCN);
    rf_wait();
    rf_byte(reg & 0x7F);
    rf_byte((val >> 8) as u8);
    rf_byte((val & 0xFF) as u8);
    rf_end();
}

pub fn read_reg(reg: u8) -> u16 {
    let mut v: u16 = 0;
    set_low(Port::C, RF_SCN);
    rf_wait();
    rf_byte(reg | 0x80);
    set_low(Port::C, RF_SCK);
    rf_wait();

    unsafe {
        modify32(GPIOC_MODER, |r| r & !(3 << 28));
    }
    for _ in 0..16 {
        set_high(Port::C, RF_SCK);
        rf_wait();
        let bit = is_high(Port::C, RF_SDA) as u16;
        v = (v << 1) | bit;
        set_low(Port::C, RF_SCK);
        rf_wait();
    }
    unsafe {
        modify32(GPIOC_MODER, |r| r | (1 << 28));
    }
    rf_end();
    v
}

pub fn init() {
    for pin in [RF_SCK, RF_SDA, RF_SCN, RX_A, TX_A, TX_B, RX_B, SPK, TX_LAMP, RX_LAMP] {
        make_output(Port::C, pin);
    }
    make_output(Port::A, 13);
    set_high(Port::A, 13);

    set_low(Port::C, TX_A);
    set_low(Port::C, TX_B);
    set_low(Port::C, TX_LAMP);
    set_low(Port::C, RX_LAMP);
    set_low(Port::C, SPK);
    set_high(Port::C, RF_SCN);

    for chunk in RF_INIT_SEQ.chunks_exact(3) {
        let reg = chunk[0];
        let val = ((chunk[1] as u16) << 8) | (chunk[2] as u16);
        write_reg(reg, val);
    }
    set_audio_gain(7);
}

/// Sets AF output gain (0..15) via register 0x47.
pub fn set_audio_gain(af_gain: u8) {
    let g = (af_gain & 0x0F) as u16;
    write_reg(0x47, 0x6040 | (g << 8));
}

/// Configures squelch threshold (reg 0x78) for the target frequency and squelch level (0..9).
pub fn set_squelch(freq_10hz: u32, level: u8) {
    if level == 0 {
        write_reg(0x78, 0x0000);
        return;
    }
    let mhz = freq_10hz / 100_000;
    if mhz < 130 {
        write_reg(0x78, 0x726F);
        return;
    }
    let corr: i32 = match mhz {
        136..=149 => 10,
        150..=154 => 8,
        155..=164 => 6,
        165..=169 => 4,
        170..=180 => 2,
        400..=449 => 30,
        450..=459 => 28,
        460..=469 => 26,
        470..=660 => 25,
        _ => 15,
    };
    let open = (0x73 + (level as i32) - corr).clamp(1, 255) as u16;
    let close = open.saturating_sub(1);
    write_reg(0x78, (open << 8) | close);
}

/// Tunes BK4819 to `freq_10hz` (e.g., 162_550_00 = 162.550 MHz NOAA) and starts RX DSP.
pub fn set_rx_frequency(freq_10hz: u32, wide_fm: bool) {
    if freq_10hz < 30_000_000 {
        set_high(Port::C, RX_A);
        set_low(Port::C, RX_B);
    } else {
        set_high(Port::C, RX_B);
        set_low(Port::C, RX_A);
    }

    write_reg(0x48, 0xB289);
    write_reg(0x30, 0x0000);
    write_reg(0x38, (freq_10hz & 0xFFFF) as u16);
    write_reg(0x39, (freq_10hz >> 16) as u16);
    write_reg(0x43, if wide_fm { 0x3028 } else { 0x4048 });
    write_reg(0x25, 0xADA0);
    write_reg(0x30, 0x0200);
    write_reg(0x30, 0xBFF1);
}

pub fn read_rssi_raw() -> u16 {
    read_reg(0x67) & 0x01FF
}

pub fn is_squelch_open() -> bool {
    (read_reg(0x0C) & 0x0002) != 0
}

pub fn set_speaker_amp(on: bool) {
    if on {
        set_high(Port::C, SPK);
        set_high(Port::C, RX_LAMP);
    } else {
        set_low(Port::C, SPK);
        set_low(Port::C, RX_LAMP);
    }
}


/// Fast frequency step for spectrum sweep: writes 0x38/0x39, resets VCO (0x30), waits for PLL lock, and reads RSSI (0x67).
pub fn sample_rssi_at(freq_10hz: u32) -> u16 {
    if freq_10hz < 30_000_000 {
        set_high(Port::C, RX_A);
        set_low(Port::C, RX_B);
    } else {
        set_high(Port::C, RX_B);
        set_low(Port::C, RX_A);
    }
    write_reg(0x38, (freq_10hz & 0xFFFF) as u16);
    write_reg(0x39, (freq_10hz >> 16) as u16);
    write_reg(0x30, 0x0000);
    write_reg(0x30, 0xBFF1);
    for _ in 0..3500 {
        cortex_m::asm::nop();
    }
    read_reg(0x67) & 0x01FF
}
