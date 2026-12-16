# Spectral-32 mechanics

## Evidence and analysis boundary

The supplied archive is a firmware repository, not a desktop executable. Its firmware image is a raw Cortex-M0 Thumb binary based at `0x08001000`. Deep-mode analysis was attempted, but Ghidra's cached project failed to open because the requested program file `target-70d8f9695552` was missing (`ghidra-cache/70d8f96955522fc7-f2dfab6faedc84f0.bridge.log`). The fallback analyzer reports only one 104-byte `entry` function at `0x08001000`; its pseudocode is 24 inline ARM instructions with no calls, not meaningful Thumb firmware logic. UI-string references are also unavailable: the two `Squelch` strings at `0x0801715E` and `0x0801838B` have no recovered xrefs or containing functions. I did not use this unreliable pseudocode to invent mechanics. The implementation continues to use the verified browser-installer source and protocol documentation below; those source functions have line locations, not native function addresses.

## Verified installer rules implemented

| Behavior | Value or rule | Evidence location |
|---|---|---|
| USB programming link | 115200 baud, 8 data bits, no parity, 1 stop bit | `docs/HARDWARE.md`, update loader section; installer `openLink` |
| Payload block size | Exactly 1024 bytes; pad the final block with `0xFF` | Installer `storeImage` (around lines 561–640); `docs/HARDWARE.md` |
| Firmware size | 5–120 blocks (5,120–122,880 bytes) | Installer `storeImage` and `programImage`; hardware map allows 120 KB |
| Program flash base | `0x08001000`; the first 4 KB (`0x08000000`–`0x08000FFF`) is the protected factory loader | `docs/HARDWARE.md` |
| Stack pointer guard | `(word & 0x2FFE0000) == 0x20000000` | Installer `programImage` around lines 341–360; loader rule in `docs/HARDWARE.md` |
| Reset vector guard | Thumb bit set; vector address within `[0x08001000, 0x08001000 + image length)` | Installer `programImage` around lines 341–360 |
| Loader frames | `AA cmd arg length_hi length_lo data… crc_hi crc_lo EF`; CRC covers command through payload | Installer `packFrame` around lines 481–500; `docs/HARDWARE.md` |
| Frame checksum | CRC-16/XMODEM, initial value 0, polynomial `0x1021`, transmitted big-endian | Installer `crc16` around lines 201–240 and `packFrame`; hardware protocol notes |
| Loader handshake | Repeated command `0x42` probes; then command `0x01` with `BOOTLOADER`, command `0x04` with block count, command `0x03` for ordered blocks, and `0x45` to restart | Installer `catchLoader` and `storeImage` around lines 481–640; `docs/HARDWARE.md` |
| Block transform | Blocks 0, 1 and the final two stay plain. Interior block indexes `n % 3 == 1` XOR with repeating `KDHT`; `n % 3 == 2` XOR with repeating `RBGI`. Values `00`, `FF`, the key byte and its complement are preserved. | `docs/HARDWARE.md`, update loader section |
| Channel table | `CHTB` magic, little-endian count, 28-byte records; 128 total slots, with up to 118 imported channels plus 10 default weather/satellite entries | Installer `buildChannelTable` around lines 281–360; `src/chans.h` |
| Frequency storage | MHz × 100,000, in 10 Hz units; transmit offsets use the same units | Installer `chirpChan` around lines 281–340; `docs/HARDWARE.md` |
| CHIRP CSV frequency input | Original installer expects MHz; Spectral-32 also accepts standard Hz values and normalizes them to MHz before encoding | Installer `chirpChan`; Spectral-32 `src/channels.rs::parse_mhz` |
| Standard CTCSS tones | Nearest standard tone within 0.6 Hz; table has 50 entries | Installer `STD_TONES` and `toneNo` around lines 201–300 |

## Firmware facts observed in the supplied image

The raw image's first two little-endian 32-bit words at `0x08001000` are stack pointer `0x20002000` and reset vector `0x08001011` (Thumb bit set), confirmed by the bytes and typed reads. Both values pass the app's generic stack-pointer mask and reset-vector range/Thumb checks; the app correctly validates these fields per image rather than hard-coding the bundled image's exact vector values. `main.c` source confirms a 96 MHz Cortex-M0 and initializes the UI to channel mode, squelch 3, a 12.5 kHz tuning step, FM 94.9 MHz, and VFO side B at 146.520 MHz. These are radio defaults, not user-programmable desktop settings.

## Estimated decisions

The app's dark navy/cyan visual theme, card spacing, and desktop layout are original design choices, not recovered firmware mechanics. This implementation uses read-only file checks before any port access, then a clearly separate one-way flash confirmation. Hardware transfer success has not been validated against a physical UV-32; the on-screen protocol follows the static source and docs.
