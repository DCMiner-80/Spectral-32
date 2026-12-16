use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::io::{self, Write};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

pub const BLOCK_SIZE: usize = 1024;
pub const MAX_BLOCKS: usize = 120;
pub const MIN_BLOCKS: usize = 5;
pub const FIRMWARE_BASE: u32 = 0x0800_1000;
pub const BAUD_RATE: u32 = 115_200;

#[derive(Debug, Clone)]
pub struct FirmwareCheck {
    pub blocks: usize,
    pub stack_pointer: u32,
    pub reset_vector: u32,
    pub crc16: u16,
}

pub fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub fn validate_firmware(bytes: &[u8]) -> Result<FirmwareCheck, String> {
    if bytes.len() < MIN_BLOCKS * BLOCK_SIZE {
        return Err(format!(
            "Image is too small: at least {} KB is required.",
            MIN_BLOCKS
        ));
    }
    if bytes.len() > MAX_BLOCKS * BLOCK_SIZE {
        return Err(format!(
            "Image is larger than the {} KB program area.",
            MAX_BLOCKS
        ));
    }
    if bytes.len() < 8 {
        return Err("The image is missing its startup vectors.".to_owned());
    }

    let stack_pointer = u32::from_le_bytes(bytes[0..4].try_into().expect("four bytes"));
    let reset_vector = u32::from_le_bytes(bytes[4..8].try_into().expect("four bytes"));
    if stack_pointer & 0x2FFE_0000 != 0x2000_0000 {
        return Err(format!(
            "The startup stack pointer 0x{stack_pointer:08X} does not look like radio RAM."
        ));
    }
    if reset_vector & 1 != 1 {
        return Err("The startup address is not a Thumb-mode entry point.".to_owned());
    }
    if reset_vector < FIRMWARE_BASE || reset_vector >= FIRMWARE_BASE + bytes.len() as u32 {
        return Err(format!(
            "The startup address 0x{reset_vector:08X} is outside this image."
        ));
    }

    Ok(FirmwareCheck {
        blocks: bytes.len().div_ceil(BLOCK_SIZE),
        stack_pointer,
        reset_vector,
        crc16: crc16_xmodem(bytes),
    })
}

pub fn pack_frame(command: u8, argument: u8, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(&[command, argument, (data.len() >> 8) as u8, data.len() as u8]);
    body.extend_from_slice(data);
    let crc = crc16_xmodem(&body);
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.push(0xAA);
    frame.extend_from_slice(&body);
    frame.extend_from_slice(&crc.to_be_bytes());
    frame.push(0xEF);
    frame
}

pub fn scramble_block(block: &mut [u8], index: usize, total: usize) {
    if block.len() != BLOCK_SIZE || index < 2 || index >= total.saturating_sub(2) {
        return;
    }
    let key: &[u8; 4] = match index % 3 {
        1 => b"KDHT",
        2 => b"RBGI",
        _ => return,
    };
    for (offset, byte) in block.iter_mut().enumerate() {
        let key_byte = key[offset % key.len()];
        if *byte != 0 && *byte != 0xFF && *byte != key_byte && *byte != (key_byte ^ 0xFF) {
            *byte ^= key_byte;
        }
    }
}

#[derive(Debug, Clone)]
pub enum FlashEvent {
    Log(String),
    Progress(usize, usize),
    Finished(Result<(), String>),
}

fn log(tx: &Sender<FlashEvent>, text: impl Into<String>) {
    let _ = tx.send(FlashEvent::Log(text.into()));
}

#[derive(Debug, Clone, Copy)]
struct LoaderReply {
    command: u8,
    status: u8,
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn read_byte_until(port: &mut dyn SerialPort, deadline: Instant) -> Result<Option<u8>, String> {
    let mut byte = [0u8; 1];
    loop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        match port.read(&mut byte) {
            Ok(0) => continue,
            Ok(_) => return Ok(Some(byte[0])),
            Err(error) if is_timeout(&error) => {}
            Err(error) => return Err(format!("Serial read failed: {error}")),
        }
    }
}

fn read_rest_until(
    port: &mut dyn SerialPort,
    output: &mut [u8],
    deadline: Instant,
) -> Result<bool, String> {
    let mut offset = 0;
    while offset < output.len() {
        match read_byte_until(port, deadline)? {
            Some(byte) => {
                output[offset] = byte;
                offset += 1;
            }
            None => return Ok(false),
        }
    }
    Ok(true)
}

fn read_loader_frame(
    port: &mut dyn SerialPort,
    timeout: Duration,
) -> Result<Option<LoaderReply>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let Some(start) = read_byte_until(port, deadline)? else {
            return Ok(None);
        };
        if start != 0xAA {
            continue;
        }
        let mut rest = [0u8; 7];
        if !read_rest_until(port, &mut rest, deadline)? {
            return Ok(None);
        }
        if rest[6] != 0xEF || crc16_xmodem(&rest[..4]) != u16::from_be_bytes([rest[4], rest[5]]) {
            continue;
        }
        if rest[2] != 0 || rest[3] != 0 {
            continue;
        }
        return Ok(Some(LoaderReply {
            command: rest[0],
            status: rest[1],
        }));
    }
}

fn send_command(
    port: &mut dyn SerialPort,
    command: u8,
    argument: u8,
    data: &[u8],
    timeout: Duration,
    attempts: usize,
) -> Result<Option<u8>, String> {
    let frame = pack_frame(command, argument, data);
    for attempt in 0..attempts {
        port.write_all(&frame)
            .map_err(|error| format!("Serial write failed: {error}"))?;
        port.flush()
            .map_err(|error| format!("Could not flush the serial port: {error}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match read_loader_frame(port, remaining.min(Duration::from_millis(150)))? {
                Some(reply) if reply.command == command => {
                    if reply.status != 0xE1 || attempt + 1 == attempts {
                        return Ok(Some(reply.status));
                    }
                    break;
                }
                Some(_) => {}
                None => break,
            }
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(None)
}

fn wait_for_loader(port: &mut dyn SerialPort, tx: &Sender<FlashEvent>) -> Result<(), String> {
    let enter = pack_frame(0x42, 0, &[]);
    let deadline = Instant::now() + Duration::from_secs(8);
    log(tx, "Looking for the radio bootloader…");
    while Instant::now() < deadline {
        port.write_all(&enter)
            .map_err(|error| format!("Could not send the bootloader probe: {error}"))?;
        port.flush()
            .map_err(|error| format!("Could not flush the bootloader probe: {error}"))?;
        if let Some(reply) = read_loader_frame(port, Duration::from_millis(35))? {
            if reply.command == 0x42 {
                return match reply.status {
                    0x06 | 0xE5 => {
                        log(tx, "Bootloader is responding.");
                        Ok(())
                    }
                    status => Err(format!(
                        "The bootloader rejected entry (status 0x{status:02X})."
                    )),
                };
            }
        }
        thread::sleep(Duration::from_millis(30));
    }
    Err(
        "No bootloader response. Check the cable and COM port, then turn the radio on normally."
            .to_owned(),
    )
}

fn require_ack(
    port: &mut dyn SerialPort,
    stage: &str,
    command: u8,
    argument: u8,
    data: &[u8],
    attempts: usize,
) -> Result<(), String> {
    match send_command(
        port,
        command,
        argument,
        data,
        Duration::from_secs(2),
        attempts,
    )? {
        Some(0x06) => Ok(()),
        Some(0xE1) => Err(format!(
            "The bootloader rejected the {stage} frame as invalid."
        )),
        Some(0xE2) => Err(format!(
            "The bootloader reported an out-of-order {stage} frame."
        )),
        Some(0xE3) => Err(format!("The bootloader could not store the {stage} frame.")),
        Some(0xE5) => Err(format!("The bootloader cannot accept {stage} right now.")),
        Some(status) => Err(format!(
            "The bootloader refused {stage} (status 0x{status:02X})."
        )),
        None => Err(format!("The bootloader stopped responding during {stage}.")),
    }
}

pub fn flash_image(port_name: &str, image: &[u8], tx: &Sender<FlashEvent>) -> Result<(), String> {
    let check = validate_firmware(image)?;
    let mut port = serialport::new(port_name, BAUD_RATE)
        .data_bits(DataBits::Eight)
        .stop_bits(StopBits::One)
        .parity(Parity::None)
        .flow_control(FlowControl::None)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|error| format!("Could not open {port_name}: {error}"))?;

    log(
        tx,
        format!("Opened {port_name} at {BAUD_RATE} baud (8-N-1)."),
    );
    wait_for_loader(port.as_mut(), tx)?;
    require_ack(
        port.as_mut(),
        "bootloader greeting",
        0x01,
        0,
        b"BOOTLOADER",
        3,
    )?;
    require_ack(
        port.as_mut(),
        "block count",
        0x04,
        0,
        &[check.blocks as u8],
        3,
    )?;
    log(tx, format!("Writing {} ordered 1 KB blocks…", check.blocks));

    for index in 0..check.blocks {
        let start = index * BLOCK_SIZE;
        let end = (start + BLOCK_SIZE).min(image.len());
        let mut block = [0xFFu8; BLOCK_SIZE];
        block[..end - start].copy_from_slice(&image[start..end]);
        scramble_block(&mut block, index, check.blocks);
        let mut accepted = false;
        let mut unanswered = false;
        for _ in 0..4 {
            match send_command(
                port.as_mut(),
                0x03,
                index as u8,
                &block,
                Duration::from_secs(6),
                1,
            )? {
                Some(0x06) => {
                    accepted = true;
                    break;
                }
                Some(0xE2) if unanswered => {
                    accepted = true;
                    break;
                }
                None => unanswered = true,
                Some(0xE1 | 0xE3) => {}
                Some(0xE2) => {
                    return Err(format!(
                        "The bootloader expected a different block before block {}.",
                        index + 1
                    ));
                }
                Some(status) => {
                    return Err(format!(
                        "The bootloader refused block {} (status 0x{status:02X}).",
                        index + 1
                    ));
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
        if !accepted {
            return Err(format!("Block {} could not be confirmed. The protected loader is untouched; reconnect and retry the update.", index + 1));
        }
        let _ = tx.send(FlashEvent::Progress(index + 1, check.blocks));
    }

    let finish = pack_frame(0x45, 0, &[]);
    port.write_all(&finish).map_err(|error| {
        format!("All blocks were sent, but the restart command failed: {error}")
    })?;
    port.flush().map_err(|error| {
        format!("All blocks were sent, but the restart command could not flush: {error}")
    })?;
    log(
        tx,
        "All firmware blocks were accepted; the radio restart command was sent.",
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_xmodem_check_value() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31C3);
    }

    #[test]
    fn packed_frame_has_big_endian_crc_and_terminator() {
        let frame = pack_frame(0x01, 0, b"BOOTLOADER");
        assert_eq!(&frame[..5], &[0xAA, 0x01, 0, 0, 10]);
        assert_eq!(frame.last(), Some(&0xEF));
        assert_eq!(
            crc16_xmodem(&frame[1..frame.len() - 3]),
            u16::from_be_bytes([frame[frame.len() - 3], frame[frame.len() - 2]])
        );
    }

    #[test]
    fn firmware_vectors_and_size_are_checked() {
        let mut image = vec![0xFF; MIN_BLOCKS * BLOCK_SIZE];
        image[..4].copy_from_slice(&0x2000_2000u32.to_le_bytes());
        image[4..8].copy_from_slice(&0x0800_1011u32.to_le_bytes());
        assert!(validate_firmware(&image).is_ok());
        image[4..8].copy_from_slice(&(FIRMWARE_BASE + 8).to_le_bytes());
        assert!(validate_firmware(&image).is_err());
        assert!(validate_firmware(&vec![0; MIN_BLOCKS * BLOCK_SIZE - 1]).is_err());
    }

    #[test]
    fn first_and_last_two_blocks_are_not_scrambled() {
        let original = [0x5Au8; BLOCK_SIZE];
        for index in [0, 1, 3, 4] {
            let mut block = original;
            scramble_block(&mut block, index, 5);
            assert_eq!(block, original);
        }
        let mut middle = original;
        scramble_block(&mut middle, 2, 5);
        assert_ne!(middle, original);
    }
}
