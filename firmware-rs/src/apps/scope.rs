use crate::board::gpio::{set_high, set_low, LCD_CS, LCD_DC};
use crate::board::mmio::w32;
use crate::drivers::{
    bk4819, font,
    lcd::{self, cmd, data16, wr_byte},
};

const BINS: usize = 64;
const WF_ROWS: usize = 40;
const BAR_TOP: u16 = 148;
const BAR_H: u16 = 56;
const WF_TOP: u16 = 208;
const X0: u16 = 24; // 64 bins * 3 px = 192 px wide (centered on 240 px screen)

static mut WATERFALL: [[u8; BINS]; WF_ROWS] = [[0; BINS]; WF_ROWS];
static mut PEAK: [u8; BINS] = [0; BINS];
static mut WF_HEAD: usize = 0;

/// Maps RSSI (0..220) to an RGB565 thermal/SDR waterfall palette.
#[inline]
fn rssi_to_rgb565(rssi: u8) -> u16 {
    if rssi < 85 {
        0x0008 // deep navy noise floor
    } else if rssi < 110 {
        0x0195 // cobalt blue
    } else if rssi < 135 {
        0x07FF // bright cyan
    } else if rssi < 160 {
        0xFFE0 // yellow
    } else {
        0xF800 // strong signal red
    }
}

pub fn reset() {
    unsafe {
        WATERFALL = [[0; BINS]; WF_ROWS];
        PEAK = [0; BINS];
        WF_HEAD = 0;
    }
}

/// Runs one 64-bin sweep centered on `center_10hz` with total span `span_10hz`,
/// restores `center_10hz` RX afterward, and renders the spectrum + waterfall.
pub fn sweep_and_draw(center_10hz: u32, span_10hz: u32) {
    bk4819::set_speaker_amp(false);

    let step = span_10hz / (BINS as u32);
    let start = center_10hz.saturating_sub(span_10hz / 2);

    let mut row = [0u8; BINS];
    for i in 0..BINS {
        let f = start + (i as u32) * step;
        let raw = bk4819::sample_rssi_at(f).min(255) as u8;
        row[i] = raw;
        unsafe {
            if raw > PEAK[i] {
                PEAK[i] = raw;
            } else if PEAK[i] > 2 {
                PEAK[i] -= 2;
            }
        }
    }

    // Retune back to active VFO frequency immediately after sweep
    bk4819::set_squelch(center_10hz, 3);
    bk4819::set_rx_frequency(center_10hz, false);

    // Draw header label for active span
    let span_label: &[u8] = match span_10hz {
        50_000 => b"SCOPE +-250KHZ  *:EXIT",
        100_000 => b"SCOPE +-500KHZ  *:EXIT",
        _ => b"SCOPE +-1.0MHZ  *:EXIT",
    };
    font::draw_str(24, 134, span_label, 0x2EB7, 0x0000, 1);

    // Render 64 spectrum bars + peak-hold markers (3 px wide per bin)
    for i in 0..BINS {
        let x = X0 + (i as u16) * 3;
        let val = row[i].saturating_sub(70) as u16;
        let bh = ((val * BAR_H) / 140).min(BAR_H);
        let top_blank = BAR_H - bh;

        if top_blank > 0 {
            lcd::fill_rect(x, BAR_TOP, 2, top_blank, 0x0842);
        }
        if bh > 0 {
            lcd::fill_rect(x, BAR_TOP + top_blank, 2, bh, 0x2EB7);
        }

        let pk_val = unsafe { PEAK[i] }.saturating_sub(70) as u16;
        let ph = ((pk_val * BAR_H) / 140).min(BAR_H.saturating_sub(1));
        lcd::fill_rect(x, BAR_TOP + (BAR_H - 1 - ph), 2, 1, 0xFE62);
    }

    // Push row into ring buffer and stream 40x64 waterfall (each cell = 3x2 px)
    unsafe {
        WF_HEAD = if WF_HEAD == 0 { WF_ROWS - 1 } else { WF_HEAD - 1 };
        WATERFALL[WF_HEAD] = row;

        let wf_w = (BINS as u16) * 3;
        let wf_h = (WF_ROWS as u16) * 2;
        cmd(0x2A);
        data16(X0);
        data16(X0 + wf_w - 1);
        cmd(0x2B);
        data16(WF_TOP);
        data16(WF_TOP + wf_h - 1);
        cmd(0x2C);

        set_low(LCD_CS.0, LCD_CS.1);
        set_high(LCD_DC.0, LCD_DC.1);

        for r in 0..WF_ROWS {
            let idx = (WF_HEAD + r) % WF_ROWS;
            let line = &WATERFALL[idx];
            for _dup_y in 0..2 {
                for &rval in line.iter() {
                    let c = rssi_to_rgb565(rval);
                    let hi = (c >> 8) as u8;
                    let lo = (c & 0xFF) as u8;
                    wr_byte(hi);
                    wr_byte(lo);
                    wr_byte(hi);
                    wr_byte(lo);
                    wr_byte(hi);
                    wr_byte(lo);
                }
            }
        }

        set_high(LCD_CS.0, LCD_CS.1);
        w32((crate::board::gpio::Port::B as u32) + 0x18, 0xF000);
    }
}
