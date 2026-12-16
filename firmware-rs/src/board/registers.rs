use core::ptr::{read_volatile, write_volatile};

#[inline(always)]
pub unsafe fn mmio_write32(addr: usize, val: u32) {
    write_volatile(addr as *mut u32, val);
}

#[inline(always)]
pub unsafe fn mmio_read32(addr: usize) -> u32 {
    read_volatile(addr as *const u32)
}

#[inline(always)]
pub unsafe fn mmio_modify32<F: FnOnce(u32) -> u32>(addr: usize, f: F) {
    let val = read_volatile(addr as *const u32);
    write_volatile(addr as *mut u32, f(val));
}
