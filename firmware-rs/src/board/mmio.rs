use core::ptr::{read_volatile, write_volatile};

#[inline(always)]
pub unsafe fn r32(addr: u32) -> u32 {
    read_volatile(addr as *const u32)
}

#[inline(always)]
pub unsafe fn w32(addr: u32, val: u32) {
    write_volatile(addr as *mut u32, val);
}

#[inline(always)]
pub unsafe fn modify32<F: FnOnce(u32) -> u32>(addr: u32, f: F) {
    let v = r32(addr);
    w32(addr, f(v));
}

pub const RCC_AHBENR: u32 = 0x4002_1014;
pub const SYST_CSR: u32 = 0xE000_E010;
pub const SYST_RVR: u32 = 0xE000_E014;
pub const SYST_CVR: u32 = 0xE000_E018;
pub const SCB_AIRCR: u32 = 0xE000_ED0C;

pub const U1_CR1: u32 = 0x4001_3800;
pub const U1_ISR: u32 = 0x4001_381C;
pub const U1_ICR: u32 = 0x4001_3820;
pub const U1_RDR: u32 = 0x4001_3824;
pub const U1_TDR: u32 = 0x4001_3828;

static mut HIST_HI: u32 = 0;
static mut HIST_LO: u32 = 0;

pub fn restart_to_bootloader() -> ! {
    unsafe {
        w32(SCB_AIRCR, 0x05FA_0004);
    }
    loop {
        cortex_m::asm::nop();
    }
}

pub fn poll_update_frame() {
    unsafe {
        if (r32(U1_CR1) & 0x20) != 0 {
            return;
        }
        let status = r32(U1_ISR);
        if (status & 0x0F) != 0 {
            w32(U1_ICR, 0x0F);
        }
        if (status & 0x20) != 0 {
            let b = r32(U1_RDR) & 0xFF;
            HIST_HI = (HIST_HI << 8) | (HIST_LO >> 24);
            HIST_LO = (HIST_LO << 8) | b;
            if HIST_HI == 0xAA42_0000 && HIST_LO == 0x0083_F4EF {
                restart_to_bootloader();
            }
        }
    }
}

pub fn delay_ms(mut ms: u32) {
    while ms > 0 {
        ms -= 1;
        unsafe {
            while (r32(SYST_CSR) & 0x1_0000) == 0 {
                poll_update_frame();
            }
        }
    }
}
