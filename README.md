# Spectral-32

Open-source `#![no_std]` Rust custom firmware for the **Baofeng UV-32** handheld transceiver.

Spectral-32 targets the UV-32's **FMD FT32F072-family ARM Cortex-M0** microcontroller (96 MHz, `thumbv6m-none-eabi`), providing direct hardware drivers for the ST7789 240x320 display, 4x4 keypad matrix + rotary encoder, Beken BK4819-compatible RF transceiver, and a real-time 64-bin RF spectrum scope with a scrolling waterfall.

> **Safety & Legal Notice:** Spectral-32 currently operates in **receive-only (RX) mode** (`PC1` UHF TX and `PC2` VHF TX paths are held low). Always comply with local amateur radio, GMRS, and RF spectrum regulations when modifying or operating transceiver firmware.

---

## Features

- **Bare-Metal `#![no_std]` Rust Firmware (`firmware-rs/`):** Zero-dependency `cortex-m` / `cortex-m-rt` implementation that fits in under 8 KB of flash (well within the 120 KB application ceiling at `0x08001000`-`0x0801EFFF`).
- **ST7789 8-Bit Parallel Display Driver (`src/drivers/lcd.rs` & `font.rs`):** Full 240x320 RGB565 initialization, fast rectangle fills, and a scalable 5x7 ASCII bitmap font renderer.
- **BK4819 RF Transceiver Driver (`src/drivers/bk4819.rs`):** Bit-banged 3-wire SPI control (`PC13`-`PC15`), automatic VHF (`PC0`) / UHF (`PC3`) front-end path switching, band-compensated squelch thresholds (`0x78`), and live RSSI readout (`0x67`).
- **Real-Time Spectrum Scope & Waterfall (`src/apps/scope.rs`):** Sweeps 64 frequency bins around the active VFO with peak-hold markers and a 40-row thermal RGB565 scrolling waterfall (`+/-250 kHz`, `+/-500 kHz`, and `+/-1.0 MHz` spans).
- **Keypad & Rotary Encoder Input (`src/drivers/keypad.rs`):** Direct 6-digit MHz frequency entry, VHF/UHF band toggle, rotary detent tuning, and dedicated side-key squelch monitor.
- **Bootloader-Safe Recovery (`src/board/mmio.rs`):** Continuously polls `USART1` (`115200 8N1`) for the factory bootloader's `AA 42 00 00 00 83 F4 EF` update trigger so new builds can be flashed without power-cycling.

---

## Hardware Architecture (Baofeng UV-32)

| Subsystem | MCU Pins / Bus | Notes |
| :--- | :--- | :--- |
| **MCU & Memory** | FT32F072 (Cortex-M0 @ 96 MHz) | 128 KB Flash (`0x08001000` app offset), 16 KB SRAM (`0x20000000`) |
| **LCD (240x320 ST7789)** | `PB8`-`PB15` (D0-D7), `PC10` CS, `PC11` D/C, `PC12` WR, `PF6` RST, `PA4` BL | 8-bit parallel RGB565; data lines shared with keypad rows |
| **RF Transceiver (BK4819)** | `PC13` SCK, `PC14` SDA, `PC15` SCN | `PC0` VHF RX, `PC3` UHF RX, `PC4` SPK amp, `PC7` RX LED, `PA13` audio mux |
| **Keypad & Rotary Knob** | `PB2`-`PB5` cols, `PB12`-`PB15` rows, `PF7` / `PD2` side keys | `PC8` / `PC9` quadrature rotary encoder; `PA10` PTT / UART RX |
| **Programming UART** | `PA9` (TX), `PA10` (RX) via K-plug cable | 115200 8N1; XMODEM CRC-16 + `KDHT`/`RBGI` XOR block loader |

---

## Controls

| Key | Action |
| :--- | :--- |
| **`0`-`9`** | Type a 6-digit frequency in kHz (e.g., `1 4 6 5 2 0` -> `146.5200 MHz`) |
| **`OK`** | Confirm partial frequency entry |
| **`Back`** | Delete last entered digit or cancel entry |
| **`P1` / `#`** | Toggle between saved VHF and UHF VFO frequencies |
| **`*`** | Toggle live 64-bin RF Spectrum Scope & Waterfall |
| **`P2`** | Cycle spectrum sweep span (`+/-250 kHz`, `+/-500 kHz`, `+/-1.0 MHz`) while in Scope mode |
| **Rotary Knob / `Up` / `Down`** | Step active VFO frequency by +/-25 kHz |
| **`Side0` (Lower Side Key)** | Hold to force squelch open (Monitor) |

---

## Building from Source

### Prerequisites
- Rust toolchain with the `thumbv6m-none-eabi` target and `llvm-tools`:
  ```bash
  rustup target add thumbv6m-none-eabi
  rustup component add llvm-tools
  cargo install cargo-binutils
  ```

### Compile & Generate `spectral-32.bin`
```bash
cd firmware-rs
cargo build --release
cd ..
rust-objcopy -O binary firmware-rs/target/thumbv6m-none-eabi/release/spectral-32 spectral-32.bin
```

---

## Flashing to the UV-32

> **Warning:** Flashing custom firmware overwrites the stock application partition (`0x08001000`-`0x0801EFFF`). The factory bootloader (`0x08000000`-`0x08000FFF`) is never modified, allowing repeated reflashing over the programming cable.

1. Connect a Baofeng K-plug USB programming cable (`CH340` / `CP210x` / `FTDI`) to your PC and plug it firmly into the radio.
2. Identify the serial port (`COMx` on Windows, `/dev/ttyUSB0` on Linux) and run `flash_uv32.py` (requires `pyserial`):
   ```bash
   pip install pyserial
   python flash_uv32.py COM5 spectral-32.bin
   ```
   *(If upgrading from stock firmware, power-cycle the radio immediately after starting the flasher so it catches the bootloader's 250 ms startup window.)*

---

## Repository Structure

```text
--- .cargo/config.toml              # Default thumbv6m-none-eabi cross-compilation target
--- firmware-rs/
-   --- Cargo.toml                  # Crate dependencies & size-optimized release profile
-   --- memory.x                    # STM32F0/FT32F072 Flash (0x08001000) & RAM linker map
-   --- src/
-       --- main.rs                 # Entry point, VFO state machine & UI loop
-       --- apps/
-       -   --- scope.rs            # 64-bin spectrum analyzer & 40-row RGB565 waterfall
-       --- board/
-       -   --- mmio.rs             # Volatile MMIO helpers, SysTick delay & UART loader poller
-       -   --- gpio.rs             # GPIO port clocks, mode config & LCD pin definitions
-       --- drivers/
-           --- bk4819.rs           # 3-wire SPI transceiver driver, squelch & fast RSSI sweep
-           --- font.rs             # 5x7 ASCII bitmap font & frequency formatter
-           --- keypad.rs           # Matrix keypad scanner, side buttons & rotary encoder
-           --- lcd.rs              # 8-bit parallel ST7789 display driver
--- flash_uv32.py                   # Serial bootloader flasher (CRC-16/XMODEM + KDHT/RBGI XOR)
```

---

## Acknowledgments & License

- Hardware register maps, pinouts, and bootloader protocol documentation were derived from the open-source [WaveX UV-32](https://github.com) project.
- Licensed under the **GNU General Public License v3.0 (`GPL-3.0-only`)**. See [`LICENSE`](LICENSE) for details.

