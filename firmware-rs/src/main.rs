#![no_std]
#![no_main]

mod apps;
mod board;
mod drivers;

use apps::scope;
use board::mmio::{delay_ms, poll_update_frame};
use cortex_m_rt::entry;
use drivers::{
    bk4819, font,
    keypad::{self, Button, RotaryEncoder},
    lcd,
};
use panic_halt as _;

const COLOR_BG: u16 = 0x0000;
const COLOR_CYAN: u16 = 0x2EB7;
const COLOR_CARD: u16 = 0x18E3;
const COLOR_FREQ: u16 = 0xFE62;
const COLOR_DIM: u16 = 0x8C72;
const COLOR_GREEN: u16 = 0x368B;
const COLOR_RED: u16 = 0xF904;
const COLOR_SEG: u16 = 0x39C7;

fn draw_home_hints() {
    lcd::fill_rect(0, 132, lcd::WIDTH, 180, COLOR_BG);
    font::draw_str(12, 140, b"0-9: TYPE FREQ  OK: SET", COLOR_DIM, COLOR_BG, 1);
    font::draw_str(12, 156, b"P1/#: VHF/UHF   *: SCOPE", COLOR_DIM, COLOR_BG, 1);
    font::draw_str(12, 172, b"SIDE0: MONITOR", COLOR_DIM, COLOR_BG, 1);
}

fn apply_frequency(freq_10hz: u32) {
    bk4819::set_squelch(freq_10hz, 3);
    bk4819::set_rx_frequency(freq_10hz, false);
    let band_label: &[u8] = if freq_10hz < 30_000_000 {
        b"VFO A  VHF  NFM  SQL 3"
    } else {
        b"VFO A  UHF  NFM  SQL 3"
    };
    font::draw_str(20, 44, band_label, COLOR_DIM, COLOR_CARD, 1);
    font::draw_freq_10hz(20, 62, freq_10hz, COLOR_FREQ, COLOR_CARD, 3);
}

fn draw_entry_buffer(digits: &[u8; 6], count: usize) {
    let mut buf = [b'-'; 7];
    buf[3] = b'.';
    for i in 0..count {
        let pos = if i < 3 { i } else { i + 1 };
        buf[pos] = b'0' + digits[i];
    }
    font::draw_str(20, 62, &buf, COLOR_CYAN, COLOR_CARD, 3);
}

fn parse_entry_10hz(digits: &[u8; 6], count: usize) -> u32 {
    let mut val_khz: u32 = 0;
    for i in 0..6 {
        let d = if i < count { digits[i] as u32 } else { 0 };
        val_khz = val_khz * 10 + d;
    }
    val_khz * 100
}

#[entry]
fn main() -> ! {
    lcd::pins_init();
    keypad::init_inputs();
    lcd::init();
    bk4819::init();

    let mut vhf_freq: u32 = 14_652_000;
    let mut uhf_freq: u32 = 44_600_000;
    let mut freq_10hz: u32 = vhf_freq;

    lcd::fill_rect(0, 0, lcd::WIDTH, lcd::HEIGHT, COLOR_BG);
    lcd::fill_rect(0, 0, lcd::WIDTH, 24, COLOR_CYAN);
    font::draw_str(8, 5, b"SPECTRAL-32 RX", COLOR_BG, COLOR_CYAN, 2);

    lcd::fill_rect(10, 36, lcd::WIDTH - 20, 88, COLOR_CARD);
    apply_frequency(freq_10hz);
    draw_home_hints();

    lcd::set_backlight(true);

    let mut encoder = RotaryEncoder::new();
    let mut last_open = false;
    let mut last_btn = Button::None;
    let mut entry_digits = [0u8; 6];
    let mut entry_len: usize = 0;
    let mut scope_active = false;
    let mut span_idx: usize = 1;
    let spans: [u32; 3] = [50_000, 100_000, 200_000];

    loop {
        poll_update_frame();

        let step = encoder.poll();
        if step != 0 && entry_len == 0 {
            freq_10hz = freq_10hz.saturating_add_signed((step as i32) * 2_500);
            if freq_10hz < 30_000_000 {
                vhf_freq = freq_10hz;
            } else {
                uhf_freq = freq_10hz;
            }
            apply_frequency(freq_10hz);
            if scope_active {
                scope::reset();
            }
        }

        let btn = keypad::scan();
        if btn != last_btn {
            match btn {
                Button::Star if entry_len == 0 => {
                    scope_active = !scope_active;
                    if scope_active {
                        lcd::fill_rect(0, 132, lcd::WIDTH, 180, COLOR_BG);
                        scope::reset();
                    } else {
                        draw_home_hints();
                    }
                }
                Button::P2 if scope_active => {
                    span_idx = (span_idx + 1) % spans.len();
                    scope::reset();
                }
                Button::Digit(d) if !scope_active => {
                    if entry_len < 6 {
                        entry_digits[entry_len] = d;
                        entry_len += 1;
                        if entry_len == 6 {
                            let new_f = parse_entry_10hz(&entry_digits, entry_len);
                            entry_len = 0;
                            if (1_800_000..=66_000_000).contains(&new_f) {
                                freq_10hz = new_f;
                                if freq_10hz < 30_000_000 {
                                    vhf_freq = freq_10hz;
                                } else {
                                    uhf_freq = freq_10hz;
                                }
                            }
                            apply_frequency(freq_10hz);
                        } else {
                            draw_entry_buffer(&entry_digits, entry_len);
                        }
                    }
                }
                Button::Ok if entry_len > 0 => {
                    let new_f = parse_entry_10hz(&entry_digits, entry_len);
                    entry_len = 0;
                    if (1_800_000..=66_000_000).contains(&new_f) {
                        freq_10hz = new_f;
                        if freq_10hz < 30_000_000 {
                            vhf_freq = freq_10hz;
                        } else {
                            uhf_freq = freq_10hz;
                        }
                    }
                    apply_frequency(freq_10hz);
                }
                Button::Back if entry_len > 0 => {
                    entry_len -= 1;
                    if entry_len == 0 {
                        apply_frequency(freq_10hz);
                    } else {
                        draw_entry_buffer(&entry_digits, entry_len);
                    }
                }
                Button::P1 | Button::Hash if entry_len == 0 => {
                    if freq_10hz < 30_000_000 {
                        vhf_freq = freq_10hz;
                        freq_10hz = uhf_freq;
                    } else {
                        uhf_freq = freq_10hz;
                        freq_10hz = vhf_freq;
                    }
                    apply_frequency(freq_10hz);
                    if scope_active {
                        scope::reset();
                    }
                }
                Button::Up if entry_len == 0 => {
                    freq_10hz = freq_10hz.saturating_add(2_500);
                    apply_frequency(freq_10hz);
                }
                Button::Down if entry_len == 0 => {
                    freq_10hz = freq_10hz.saturating_sub(2_500);
                    apply_frequency(freq_10hz);
                }
                _ => {}
            }
            last_btn = btn;
        }

        if scope_active {
            scope::sweep_and_draw(freq_10hz, spans[span_idx]);
        } else {
            let open = (btn == Button::Side0) || bk4819::is_squelch_open();
            if open != last_open {
                bk4819::set_speaker_amp(open);
                last_open = open;
            }

            let rssi = bk4819::read_rssi_raw().min(200);
            let bar_w = ((rssi as u32 * 200) / 200) as u16;
            let bar_color = if open { COLOR_GREEN } else { COLOR_RED };
            lcd::fill_rect(20, 102, bar_w, 12, bar_color);
            if bar_w < 200 {
                lcd::fill_rect(20 + bar_w, 102, 200 - bar_w, 12, COLOR_SEG);
            }
        }

        delay_ms(10);
    }
}
