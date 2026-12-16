# Spectral-32

**open-uv32-firmware** — a desktop firmware installer and CHIRP channel preparation tool for UV-32 firmware.

## Features

- Validates UV-32 firmware startup vectors and image size
- Transfers firmware over a serial bootloader with guarded confirmation
- Imports CHIRP CSV data and prepares a firmware channel table
- Native Rust desktop interface built with egui

## Build

```sh
cargo build
```

## Run

```sh
cargo run
```

## Screenshot mode

```sh
cargo run -- --screenshot shots/now.png
```

## Safety

Firmware flashing is performed only after explicit confirmation. The 4 KB factory-loader region is never included in the writable firmware area. Hardware behavior should be verified on a test radio before production use.
