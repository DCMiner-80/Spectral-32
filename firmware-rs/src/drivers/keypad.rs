use crate::board::gpio::{is_high, make_input_pullup, Port};
use crate::board::mmio::w32;

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Button {
    None,
    Multi,
    Digit(u8),
    Ok,
    Back,
    Hash,
    Star,
    Up,
    Down,
    P1,
    P2,
    Side0, // PF7 (lower)
    Side1, // PD2 (upper)
}

const DIGIT_OF: [u8; 20] = [
    0xFF, 0xFF, 0xFF, 0xFF,
    3, 6, 9, 0xFF,
    2, 5, 8, 0,
    1, 4, 7, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF,
];

const GPIOB_BSRR: u32 = (Port::B as u32) + 0x18;
const GPIOB_BRR: u32 = (Port::B as u32) + 0x28;

pub fn init_inputs() {
    make_input_pullup(Port::C, 8);
    make_input_pullup(Port::C, 9);
    make_input_pullup(Port::A, 10);
}

#[inline(always)]
fn settle() {
    for _ in 0..400 {
        cortex_m::asm::nop();
    }
}

pub fn scan_raw() -> u8 {
    let mut found: u8 = 0xFF;
    let mut count: u8 = 0;

    if !is_high(Port::F, 7) {
        found = 0x20;
        count += 1;
    }
    if !is_high(Port::D, 2) {
        found = 0x21;
        count += 1;
    }

    unsafe {
        w32(GPIOB_BSRR, 0xF000);
    }
    settle();

    let mut ground: u8 = 0;
    for c in 0..4u32 {
        if !is_high(Port::B, c + 2) {
            ground |= 1 << c;
            found = c as u8;
            count += 1;
        }
    }

    for r in 1..5u32 {
        unsafe {
            w32(GPIOB_BSRR, 0xF000);
            w32(GPIOB_BRR, 0x0800 << r);
        }
        settle();
        for c in 0..4u32 {
            if ((ground >> c) & 1) == 0 && !is_high(Port::B, c + 2) {
                found = (r * 4 + c) as u8;
                count += 1;
            }
        }
    }

    unsafe {
        w32(GPIOB_BSRR, 0xF000);
    }

    if count > 1 {
        0xFE
    } else {
        found
    }
}

pub fn scan() -> Button {
    match scan_raw() {
        0xFF => Button::None,
        0xFE => Button::Multi,
        0x20 => Button::Side0,
        0x21 => Button::Side1,
        0 => Button::Back,
        1 => Button::Ok,
        7 => Button::Hash,
        15 => Button::Star,
        16 => Button::Up,
        17 => Button::Down,
        18 => Button::P2,
        19 => Button::P1,
        idx if (idx as usize) < 20 => {
            let d = DIGIT_OF[idx as usize];
            if d <= 9 {
                Button::Digit(d)
            } else {
                Button::None
            }
        }
        _ => Button::None,
    }
}

pub struct RotaryEncoder {
    last_state: u8,
    pending: u8,
}

impl RotaryEncoder {
    pub const fn new() -> Self {
        Self {
            last_state: 0,
            pending: 0,
        }
    }

    pub fn poll(&mut self) -> i8 {
        let b0 = is_high(Port::C, 8) as u8;
        let b1 = (is_high(Port::C, 9) as u8) << 1;
        let now = b0 | b1;

        if now == self.last_state {
            return 0;
        }
        if self.pending == 0 {
            let diff = now ^ self.last_state;
            self.pending = if diff == 2 {
                1
            } else if diff == 1 {
                2
            } else {
                0
            };
        }
        self.last_state = now;
        if (now == 0 || now == 3) && self.pending != 0 {
            let delta = if self.pending == 1 { 1 } else { -1 };
            self.pending = 0;
            return delta;
        }
        0
    }
}
