import struct
import sys
import time
import serial

def crc16_xmodem(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            if crc & 0x8000:
                crc = ((crc << 1) ^ 0x1021) & 0xFFFF
            else:
                crc = (crc << 1) & 0xFFFF
    return crc

def make_frame(cmd: int, arg: int, payload: bytes = b"") -> bytes:
    body = bytes([cmd, arg]) + struct.pack(">H", len(payload)) + payload
    crc = crc16_xmodem(body)
    return b"\xAA" + body + struct.pack(">H", crc) + b"\xEF"

def obfuscate_block(block_idx: int, total_blocks: int, block: bytes) -> bytes:
    count = 5 if total_blocks < 5 else total_blocks
    if block_idx < 2 or block_idx >= count - 2 or (block_idx % 3) == 0:
        return block
    key = b"KDHT" if (block_idx % 3) == 1 else b"RBGI"
    out = bytearray(block)
    for i, b in enumerate(out):
        k = key[i & 3]
        if b not in (0x00, 0xFF, k, k ^ 0xFF):
            out[i] = b ^ k
    return bytes(out)

def wait_ack(ser: serial.Serial, timeout: float = 2.0) -> int:
    deadline = time.time() + timeout
    while time.time() < deadline:
        b = ser.read(1)
        if b:
            return b[0]
    raise TimeoutError("Timed out waiting for bootloader ACK")

def flash_firmware(port: str, bin_path: str) -> None:
    with open(bin_path, "rb") as f:
        fw = f.read()

    if len(fw) < 8:
        raise ValueError("Firmware binary too small")
    if len(fw) > 120 * 1024:
        raise ValueError(f"Firmware size ({len(fw)} B) exceeds 120 KB limit")

    sp = struct.unpack("<I", fw[:4])[0]
    if (sp & 0x2FFE0000) != 0x20000000:
        raise ValueError(f"Invalid initial SP 0x{sp:08X}; bootloader will reject binary")

    # Pad to 1024-byte blocks and enforce the loader's 5-block (5120 B) minimum
    rem = len(fw) % 1024
    if rem:
        fw += b"\xFF" * (1024 - rem)
    if len(fw) < 5 * 1024:
        fw += b"\xFF" * (5 * 1024 - len(fw))
    total_blocks = len(fw) // 1024

    print(f"Loaded {bin_path}: {len(fw)} bytes ({total_blocks} blocks), SP=0x{sp:08X}")

    with serial.Serial(port, 115200, timeout=0.03) as ser:
        ser.reset_input_buffer()
        enter_frame = b"\xAA\x42\x00\x00\x00\x83\xF4\xEF"
        greet_frame = make_frame(0x01, 0x00, b"BOOTLOADER")

        print(f"Connecting to {port} (power-cycle radio now if running stock firmware)...")
        connected = False
        for _ in range(150):
            ser.write(enter_frame)
            time.sleep(0.03)
            ser.write(greet_frame)
            time.sleep(0.03)
            rx = ser.read(64)
            if b"\x06" in rx:
                connected = True
                break

        if not connected:
            raise RuntimeError("No 0x06 greeting response from UV-32 bootloader")

        # Send block count (cmd 0x04, arg 0, payload [total_blocks])
        ser.write(make_frame(0x04, 0x00, bytes([total_blocks])))
        ack = wait_ack(ser)
        if ack != 0x06:
            raise RuntimeError(f"Block count rejected: 0x{ack:02X}")

        # Upload blocks (cmd 0x03, arg n, 1024-byte payload)
        for n in range(total_blocks):
            plain = fw[n * 1024 : (n + 1) * 1024]
            enc = obfuscate_block(n, total_blocks, plain)
            ser.write(make_frame(0x03, n, enc))
            ack = wait_ack(ser, timeout=6.0)
            if ack != 0x06:
                raise RuntimeError(f"Block {n} failed with status 0x{ack:02X}")
            print(f"\rFlashing block {n + 1}/{total_blocks}...", end="", flush=True)

        # Finish & reboot (cmd 0x45)
        ser.write(make_frame(0x45, 0x00))
        ack = wait_ack(ser)
        print(f"\nDone! Finish status: 0x{ack:02X}")

if __name__ == "__main__":
    if len(sys.argv) != 3:
        print("Usage: python flash_uv32.py <COM_PORT> <firmware.bin>")
        sys.exit(1)
    flash_firmware(sys.argv[1], sys.argv[2])
