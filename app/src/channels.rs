use csv::StringRecord;

const CHANNEL_MAGIC: &[u8; 4] = b"CHTB";
const CHANNEL_RECORD_SIZE: usize = 28;
const MAX_CHANNELS: usize = 128;
const EXTRA_CHANNELS: usize = 10;
const TONES_X10: [i32; 50] = [
    670, 693, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148, 1188,
    1230, 1273, 1318, 1365, 1413, 1462, 1514, 1567, 1598, 1622, 1655, 1679, 1713, 1738, 1773, 1799,
    1835, 1862, 1899, 1928, 1966, 1995, 2035, 2065, 2107, 2181, 2257, 2291, 2336, 2418, 2503, 2541,
];

#[derive(Clone, Debug)]
pub struct ChannelPreview {
    pub name: String,
    pub frequency_mhz: f64,
}

#[derive(Clone, Debug)]
pub struct ChannelBuild {
    pub table: Vec<u8>,
    pub imported_count: usize,
    pub total_count: usize,
    pub preview: Vec<ChannelPreview>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct Channel {
    number: u16,
    name: String,
    frequency: u32,
    shift: i32,
    tone: u8,
    flags: u8,
    dcs: u16,
    mode_power: u8,
}

fn field<'a>(record: &'a StringRecord, columns: &[(String, usize)], name: &str) -> &'a str {
    columns
        .iter()
        .find(|(column, _)| column == name)
        .and_then(|(_, index)| record.get(*index))
        .unwrap_or("")
        .trim()
}

fn parse_number(value: &str) -> f64 {
    value.trim().parse::<f64>().unwrap_or(0.0)
}

fn parse_mhz(value: &str) -> f64 {
    let frequency = parse_number(value);
    if frequency >= 1_000.0 {
        frequency / 1_000_000.0
    } else {
        frequency
    }
}

fn tone_index(value: &str) -> Option<u8> {
    let frequency = value.trim().parse::<f64>().ok()?;
    if !frequency.is_finite() || frequency <= 0.0 {
        return None;
    }
    let tenths = (frequency * 10.0).round() as i32;
    TONES_X10
        .iter()
        .enumerate()
        .map(|(index, tone)| (index, (*tone - tenths).abs()))
        .filter(|(_, delta)| *delta < 7)
        .min_by_key(|(_, delta)| *delta)
        .map(|(index, _)| (index + 1) as u8)
}

fn dcs_code(value: &str) -> Option<u16> {
    let parsed = u16::from_str_radix(value.trim(), 8).ok()?;
    (parsed > 0 && parsed < 512).then_some(parsed)
}

fn parse_channel(
    record: &StringRecord,
    columns: &[(String, usize)],
    warnings: &mut Vec<String>,
    row_number: usize,
) -> Option<Channel> {
    let mhz = parse_mhz(field(record, columns, "frequency"));
    let label = field(record, columns, "name");
    if !(100.0..600.0).contains(&mhz) {
        if !field(record, columns, "frequency").is_empty() {
            warnings.push(format!(
                "Row {row_number}: frequency is outside the 100–600 MHz supported range."
            ));
        }
        return None;
    }

    let mut name = label
        .chars()
        .map(|character| {
            if character.is_ascii() && !character.is_control() {
                character
            } else {
                '?'
            }
        })
        .collect::<String>()
        .replace(';', ",");
    name.truncate(11);
    let duplex = field(record, columns, "duplex").to_ascii_lowercase();
    let offset_mhz = parse_mhz(field(record, columns, "offset"));
    let frequency = (mhz * 100_000.0).round() as u32;
    let shift = match duplex.as_str() {
        "+" => (offset_mhz * 100_000.0).round() as i32,
        "-" => -(offset_mhz * 100_000.0).round() as i32,
        "split" if offset_mhz > 0.0 => (offset_mhz * 100_000.0).round() as i32 - frequency as i32,
        _ => 0,
    };
    let tone_mode = field(record, columns, "tone");
    let cross_mode = field(record, columns, "crossmode");
    let mut tx_kind = "";
    let mut rx_kind = "";
    let mut tx_tone = 0;
    let mut rx_tone = 0;
    let mut tx_dcs = 0;
    let mut rx_dcs = 0;

    match tone_mode {
        "Tone" => {
            tx_kind = "T";
            tx_tone = tone_index(field(record, columns, "rtonefreq")).unwrap_or(0);
            rx_kind = "-";
        }
        "TSQL" => {
            tx_kind = "T";
            rx_kind = "T";
            let receive_tone = field(record, columns, "ctonefreq");
            tx_tone = tone_index(if receive_tone.is_empty() {
                field(record, columns, "rtonefreq")
            } else {
                receive_tone
            })
            .unwrap_or(0);
            rx_tone = tx_tone;
        }
        "DTCS" => {
            tx_kind = "D";
            rx_kind = "D";
            tx_dcs = dcs_code(field(record, columns, "dtcscode")).unwrap_or(0);
            rx_dcs = tx_dcs;
        }
        "Cross" => {
            let mut parts = cross_mode.split("->");
            let send = parts.next().unwrap_or("");
            let receive = parts.next().unwrap_or("");
            match send {
                "Tone" => {
                    tx_kind = "T";
                    tx_tone = tone_index(field(record, columns, "rtonefreq")).unwrap_or(0);
                }
                "DTCS" => {
                    tx_kind = "D";
                    tx_dcs = dcs_code(field(record, columns, "dtcscode")).unwrap_or(0);
                }
                _ => {}
            }
            match receive {
                "Tone" => {
                    rx_kind = "T";
                    rx_tone = tone_index(field(record, columns, "ctonefreq")).unwrap_or(0);
                }
                "DTCS" => {
                    rx_kind = "D";
                    rx_dcs = dcs_code({
                        let receive_code = field(record, columns, "rxdtcscode");
                        if receive_code.is_empty() {
                            field(record, columns, "dtcscode")
                        } else {
                            receive_code
                        }
                    })
                    .unwrap_or(0);
                }
                _ => rx_kind = "-",
            }
        }
        _ => {}
    }

    if (tx_kind == "T" && tx_tone == 0) || (rx_kind == "T" && rx_tone == 0) {
        warnings.push(format!(
            "Row {row_number}: a non-standard CTCSS tone was omitted."
        ));
    }
    if tx_kind == "D" && rx_kind == "D" && tx_dcs != rx_dcs {
        warnings.push(format!(
            "Row {row_number}: one DCS code is used for both directions."
        ));
        rx_dcs = tx_dcs;
    }

    let mut flags = u8::from(field(record, columns, "skip") == "S");
    if duplex == "off" {
        flags |= 2;
    }
    if tx_kind == "D" && tx_dcs > 0 && field(record, columns, "dtcspolarity").starts_with('R') {
        flags |= 32;
    }
    if rx_kind == "D"
        && rx_dcs > 0
        && field(record, columns, "dtcspolarity").chars().nth(1) == Some('R')
    {
        flags |= 64;
    }
    let mut dcs = 0u16;
    let tone = if tx_kind == "T" { tx_tone } else { 0 };
    if tx_kind == "D" && tx_dcs > 0 {
        flags |= 4;
        dcs = tx_dcs;
    }
    if !rx_kind.is_empty() {
        flags |= 8;
        if rx_kind == "T" {
            dcs |= u16::from(rx_tone) << 9;
        }
        if rx_kind == "D" && rx_dcs > 0 {
            flags |= 16;
            dcs = (dcs & !0x01FF) | rx_dcs;
        }
    }

    let power = field(record, columns, "power").to_ascii_lowercase();
    let watts = power
        .chars()
        .filter(|character| character.is_ascii_digit() || *character == '.')
        .collect::<String>()
        .parse::<f64>()
        .unwrap_or(0.0);
    let power_bits = if power.contains("low") || (watts > 0.0 && watts < 2.0) {
        1
    } else if power.contains("mid") || (2.0..4.0).contains(&watts) {
        2
    } else if power.contains("high") || watts >= 4.0 {
        3
    } else {
        0
    };
    let mode = field(record, columns, "mode");
    let air_band = (108.0..137.0).contains(&mhz) || (225.0..400.0).contains(&mhz);
    let modulation = match mode {
        "FM" if air_band => 0,
        "FM" => 1,
        "NFM" => 2,
        "AM" => 3,
        "USB" => 4,
        _ => 0,
    };

    let number = field(record, columns, "location")
        .parse::<u16>()
        .ok()
        .filter(|number| *number > 0)
        .unwrap_or(row_number as u16);
    if name.is_empty() {
        name = format!("CH {number}");
    }
    Some(Channel {
        number,
        name,
        frequency,
        shift,
        tone,
        flags,
        dcs,
        mode_power: power_bits | (modulation << 2),
    })
}

fn serialize_channel(channel: &Channel, output: &mut Vec<u8>) {
    let start = output.len();
    output.resize(start + CHANNEL_RECORD_SIZE, 0);
    output[start..start + 4].copy_from_slice(&channel.frequency.to_le_bytes());
    output[start + 4..start + 8].copy_from_slice(&channel.shift.to_le_bytes());
    output[start + 8..start + 10].copy_from_slice(&channel.number.to_le_bytes());
    output[start + 10..start + 12].copy_from_slice(&channel.dcs.to_le_bytes());
    output[start + 12] = channel.tone;
    output[start + 13] = channel.flags;
    for (index, byte) in channel.name.as_bytes().iter().take(11).enumerate() {
        output[start + 14 + index] = *byte;
    }
    output[start + 27] = channel.mode_power;
}

pub fn build_channel_table(csv_text: &str) -> Result<ChannelBuild, String> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(csv_text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| format!("Could not read the CSV header: {error}"))?
        .iter()
        .enumerate()
        .map(|(index, header)| (header.trim().to_ascii_lowercase(), index))
        .collect::<Vec<_>>();
    if !headers.iter().any(|(name, _)| name == "frequency") {
        return Err("This CSV does not have a CHIRP Frequency column.".to_owned());
    }

    let mut warnings = Vec::new();
    let mut channels = Vec::new();
    for (index, row) in reader.records().enumerate() {
        let row = row.map_err(|error| format!("Could not read CSV row {}: {error}", index + 2))?;
        if let Some(channel) = parse_channel(&row, &headers, &mut warnings, index + 1) {
            channels.push(channel);
        }
    }
    if channels.is_empty() {
        return Err("No usable channel frequencies were found in the CSV.".to_owned());
    }
    let imported_count = channels.len();
    if imported_count > MAX_CHANNELS - EXTRA_CHANNELS {
        return Err(format!(
            "{} channels were found; at most {} fit in a firmware build with its built-in weather and satellite entries.",
            imported_count,
            MAX_CHANNELS - EXTRA_CHANNELS
        ));
    }

    let mut next_number = channels
        .iter()
        .map(|channel| channel.number)
        .max()
        .unwrap_or(0);
    for frequency in [
        16_240_000, 16_242_500, 16_245_000, 16_247_500, 16_250_000, 16_252_500,
    ] {
        next_number = next_number.saturating_add(1);
        let mhz = f64::from(frequency) / 100_000.0;
        channels.push(Channel {
            number: next_number,
            name: format!("WX {:.3}", mhz),
            frequency,
            shift: 0,
            tone: 0,
            flags: 1,
            dcs: 0,
            mode_power: 0,
        });
    }
    for (name, frequency) in [
        ("ISS VOICE", 14_580_000),
        ("ISS APRS", 14_582_500),
        ("ISS RPT DN", 43_780_000),
        ("SO-50 DN", 43_679_500),
    ] {
        next_number = next_number.saturating_add(1);
        channels.push(Channel {
            number: next_number,
            name: name.to_owned(),
            frequency,
            shift: 0,
            tone: 0,
            flags: 3,
            dcs: 0,
            mode_power: 0,
        });
    }

    let mut table = Vec::with_capacity(8 + channels.len() * CHANNEL_RECORD_SIZE);
    table.extend_from_slice(CHANNEL_MAGIC);
    table.extend_from_slice(&(channels.len() as u32).to_le_bytes());
    for channel in &channels {
        serialize_channel(channel, &mut table);
    }
    let preview = channels
        .iter()
        .take(8)
        .map(|channel| ChannelPreview {
            name: channel.name.clone(),
            frequency_mhz: f64::from(channel.frequency) / 100_000.0,
        })
        .collect();
    Ok(ChannelBuild {
        table,
        imported_count,
        total_count: channels.len(),
        preview,
        warnings,
    })
}

pub fn patch_firmware(image: &[u8], table: &[u8]) -> Result<Vec<u8>, String> {
    if table.len() < 8 || &table[..4] != CHANNEL_MAGIC {
        return Err("The generated channel table is not valid.".to_owned());
    }
    let occurrences = image
        .windows(CHANNEL_MAGIC.len())
        .enumerate()
        .filter(|(index, bytes)| index % 4 == 0 && *bytes == CHANNEL_MAGIC)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let position = match occurrences.as_slice() {
        [position] => *position,
        [] => {
            return Err(
                "This firmware image does not contain its aligned channel table.".to_owned(),
            )
        }
        _ => {
            return Err(
                "This firmware has more than one channel table marker; it was not changed."
                    .to_owned(),
            )
        }
    };
    let end = position
        .checked_add(table.len())
        .filter(|end| *end <= image.len())
        .ok_or_else(|| "The channel table does not fit inside this firmware image.".to_owned())?;
    let mut patched = image.to_vec();
    patched[position..end].copy_from_slice(table);
    Ok(patched)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_chirp_table_with_reserved_entries() {
        let csv = "Location,Name,Frequency,Duplex,Offset,Mode,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,Skip,Power\n1,Local,146.520000,,0,FM,,88.5,88.5,023,NN,,High\n";
        let result = build_channel_table(csv).unwrap();
        assert_eq!(result.imported_count, 1);
        assert_eq!(result.total_count, 11);
        assert_eq!(&result.table[..4], b"CHTB");
        assert_eq!(
            u32::from_le_bytes(result.table[4..8].try_into().unwrap()),
            11
        );
    }

    #[test]
    fn accepts_standard_chirp_hertz_frequencies_and_offsets() {
        let csv = "Location,Name,Frequency,Duplex,Offset,Mode\n1,Local,146520000,+,600000,FM\n";
        let result = build_channel_table(csv).unwrap();
        assert_eq!(
            u32::from_le_bytes(result.table[8..12].try_into().unwrap()),
            14_652_000
        );
        assert_eq!(
            i32::from_le_bytes(result.table[12..16].try_into().unwrap()),
            60_000
        );
        assert!((result.preview[0].frequency_mhz - 146.52).abs() < 0.001);
    }

    #[test]
    fn refuses_ambiguous_channel_markers() {
        let mut image = vec![0; 32];
        image[4..8].copy_from_slice(b"CHTB");
        image[20..24].copy_from_slice(b"CHTB");
        let table = b"CHTB\x00\x00\x00\x00";
        assert!(patch_firmware(&image, table).is_err());
    }
}
