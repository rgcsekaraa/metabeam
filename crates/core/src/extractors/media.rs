//! ISO Base Media (MP4/MOV/M4A/HEIF): walks the top-level atom/box tree and
//! reads the ftyp brand plus mvhd timing when present.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};

pub struct Mp4Extractor;

impl Extractor for Mp4Extractor {
    fn name(&self) -> &'static str {
        "mp4"
    }

    fn supports(&self, probe: &Probe) -> bool {
        // ISO BMFF files start with a size field followed by the "ftyp" box.
        probe.head.len() >= 8 && &probe.head[4..8] == b"ftyp"
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;

        let mut ns = Namespace::new("mp4");
        let mut boxes: Vec<Value> = Vec::new();
        walk_boxes(&data, 0, data.len(), 0, &mut boxes, &mut ns);
        ns.set("top_level_boxes", boxes);
        Ok(ns)
    }
}

fn walk_boxes(
    data: &[u8],
    start: usize,
    end: usize,
    depth: u8,
    boxes: &mut Vec<Value>,
    ns: &mut Namespace,
) {
    let mut i = start;
    while i + 8 <= end {
        let size32 = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let kind = String::from_utf8_lossy(&data[i + 4..i + 8]).into_owned();

        // Size 0 means "to end of file"; size 1 means a 64-bit size follows.
        let (box_size, header) = match size32 {
            0 => (end - i, 8usize),
            1 if i + 16 <= end => {
                let s = u64::from_be_bytes([
                    data[i + 8],
                    data[i + 9],
                    data[i + 10],
                    data[i + 11],
                    data[i + 12],
                    data[i + 13],
                    data[i + 14],
                    data[i + 15],
                ]);
                (s as usize, 16usize)
            }
            n => (n as usize, 8usize),
        };
        if box_size < header || i + box_size > end {
            break;
        }

        if depth == 0 {
            let mut b = Value::map();
            b.insert("type".into(), kind.clone().into());
            b.insert("size".into(), (box_size as u64).into());
            boxes.push(Value::Map(b));
        }

        let body = &data[i + header..i + box_size];
        match kind.as_str() {
            "ftyp" if body.len() >= 4 => {
                ns.set(
                    "major_brand",
                    String::from_utf8_lossy(&body[0..4]).into_owned(),
                );
                if body.len() >= 8 {
                    ns.set(
                        "minor_version",
                        u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as u64,
                    );
                }
                let brands: Vec<Value> = body[8..]
                    .chunks_exact(4)
                    .map(|c| Value::Text(String::from_utf8_lossy(c).into_owned()))
                    .collect();
                if !brands.is_empty() {
                    ns.set("compatible_brands", brands);
                }
            }
            "moov" => walk_boxes(data, i + header, i + box_size, depth + 1, boxes, ns),
            "mvhd" if body.len() >= 20 => decode_mvhd(body, ns),
            _ => {}
        }

        match i.checked_add(box_size) {
            Some(next) if next > i => i = next,
            _ => break,
        }
    }
}

fn decode_mvhd(body: &[u8], ns: &mut Namespace) {
    // Version 0 uses 32-bit timing fields; version 1 uses 64-bit.
    let version = body[0];
    let (timescale, duration) = if version == 1 && body.len() >= 28 {
        let ts = u32::from_be_bytes([body[20], body[21], body[22], body[23]]);
        let dur = u64::from_be_bytes([
            body[24], body[25], body[26], body[27], body[28], body[29], body[30], body[31],
        ]);
        (ts, dur)
    } else if body.len() >= 16 {
        let ts = u32::from_be_bytes([body[12], body[13], body[14], body[15]]);
        let dur = u32::from_be_bytes([body[16], body[17], body[18], body[19]]) as u64;
        (ts, dur)
    } else {
        return;
    };
    ns.set("timescale", timescale as u64);
    ns.set("duration_units", duration);
    if timescale > 0 {
        let seconds = duration as f64 / timescale as f64;
        ns.set("duration_seconds", (seconds * 1000.0).round() / 1000.0);
    }
}

// ---------------------------------------------------------------------------

/// ELF executables and shared objects: class, endianness, ABI, type, machine.
pub struct ElfExtractor;

impl Extractor for ElfExtractor {
    fn name(&self) -> &'static str {
        "elf"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(&[0x7F, b'E', b'L', b'F'])
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut head = [0u8; 20];
        src.read_exact(&mut head)?;

        let mut ns = Namespace::new("elf");
        ns.set("class", if head[4] == 2 { "64-bit" } else { "32-bit" });
        let little_endian = head[5] == 1;
        ns.set("endianness", if little_endian { "little" } else { "big" });
        ns.set("abi", elf_abi(head[7]));

        let e_type = if little_endian {
            u16::from_le_bytes([head[16], head[17]])
        } else {
            u16::from_be_bytes([head[16], head[17]])
        };
        ns.set("type", elf_type(e_type));

        let machine = if little_endian {
            u16::from_le_bytes([head[18], head[19]])
        } else {
            u16::from_be_bytes([head[18], head[19]])
        };
        ns.set("machine", elf_machine(machine));
        Ok(ns)
    }
}

fn elf_abi(b: u8) -> &'static str {
    match b {
        0 => "System V",
        3 => "Linux",
        6 => "Solaris",
        9 => "FreeBSD",
        _ => "other",
    }
}

fn elf_type(t: u16) -> &'static str {
    match t {
        1 => "relocatable",
        2 => "executable",
        3 => "shared object",
        4 => "core dump",
        _ => "other",
    }
}

fn elf_machine(m: u16) -> &'static str {
    match m {
        0x03 => "x86",
        0x28 => "ARM",
        0x3E => "x86-64",
        0xB7 => "AArch64",
        0xF3 => "RISC-V",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};

    /// Builds a box: 4-byte big-endian size (including header), 4-char type, body.
    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (8 + body.len()) as u32;
        let mut b = size.to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }

    #[test]
    fn mp4_supports_ftyp() {
        let data = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00");
        assert!(supports(&Mp4Extractor, &data));
        assert!(!supports(&Mp4Extractor, b"\x00\x00\x00\x08mdat"));
    }

    #[test]
    fn mp4_reads_major_brand() {
        let data = mp4_box(b"ftyp", b"mp42\x00\x00\x00\x01isommp42");
        let ns = run(&Mp4Extractor, &data).unwrap();
        assert_eq!(ns.fields["major_brand"], "mp42".into());
        assert_eq!(ns.fields["minor_version"], Value::UInt(1));
    }

    #[test]
    fn mp4_reads_compatible_brands() {
        let data = mp4_box(b"ftyp", b"isom\x00\x00\x00\x00isomavc1");
        let ns = run(&Mp4Extractor, &data).unwrap();
        if let Value::List(brands) = &ns.fields["compatible_brands"] {
            assert_eq!(brands.len(), 2);
            assert_eq!(brands[0], "isom".into());
            assert_eq!(brands[1], "avc1".into());
        } else {
            panic!("expected compatible_brands list");
        }
    }

    #[test]
    fn mp4_decodes_mvhd_duration() {
        // version 0 mvhd: version+flags(4), ctime(4), mtime(4), timescale(4), duration(4)
        let mut mvhd = vec![0u8; 4]; // version 0 + flags
        mvhd.extend_from_slice(&[0u8; 8]); // creation + modification time
        mvhd.extend_from_slice(&1000u32.to_be_bytes()); // timescale
        mvhd.extend_from_slice(&5000u32.to_be_bytes()); // duration
        let moov = mp4_box(b"mvhd", &mvhd);
        let mut data = mp4_box(b"ftyp", b"isom\x00\x00\x00\x00");
        data.extend(mp4_box(b"moov", &moov));
        let ns = run(&Mp4Extractor, &data).unwrap();
        assert_eq!(ns.fields["timescale"], Value::UInt(1000));
        assert_eq!(ns.fields["duration_seconds"], Value::Float(5.0));
    }

    #[test]
    fn mp4_zero_size_box_terminates() {
        // A box with size 0 means "to end of file"; must not loop.
        let mut data = mp4_box(b"ftyp", b"isom\x00\x00\x00\x00");
        data.extend_from_slice(&[0, 0, 0, 0, b'f', b'r', b'e', b'e']);
        let _ = run(&Mp4Extractor, &data); // must return
    }

    #[test]
    fn mp4_oversized_box_does_not_panic() {
        let mut data = vec![0xFF, 0xFF, 0xFF, 0xFF];
        data.extend_from_slice(b"ftyp");
        let _ = run(&Mp4Extractor, &data);
    }

    // -- ELF --

    /// Builds a 20-byte ELF identification + type/machine header.
    fn elf(class: u8, endian: u8, abi: u8, etype: u16, machine: u16) -> Vec<u8> {
        let mut d = vec![0x7F, b'E', b'L', b'F', class, endian, 1, abi];
        d.extend_from_slice(&[0u8; 8]); // padding to offset 16
        if endian == 1 {
            d.extend_from_slice(&etype.to_le_bytes());
            d.extend_from_slice(&machine.to_le_bytes());
        } else {
            d.extend_from_slice(&etype.to_be_bytes());
            d.extend_from_slice(&machine.to_be_bytes());
        }
        d
    }

    #[test]
    fn elf_supports_magic() {
        assert!(supports(&ElfExtractor, &[0x7F, b'E', b'L', b'F', 2]));
        assert!(!supports(&ElfExtractor, b"MZ\x90\x00"));
    }

    #[test]
    fn elf_reads_64bit_little_endian_x86_64() {
        let data = elf(2, 1, 0, 2, 0x3E);
        let ns = run(&ElfExtractor, &data).unwrap();
        assert_eq!(ns.fields["class"], "64-bit".into());
        assert_eq!(ns.fields["endianness"], "little".into());
        assert_eq!(ns.fields["type"], "executable".into());
        assert_eq!(ns.fields["machine"], "x86-64".into());
    }

    #[test]
    fn elf_reads_32bit_big_endian() {
        let data = elf(1, 2, 3, 3, 0x28);
        let ns = run(&ElfExtractor, &data).unwrap();
        assert_eq!(ns.fields["class"], "32-bit".into());
        assert_eq!(ns.fields["endianness"], "big".into());
        assert_eq!(ns.fields["abi"], "Linux".into());
        assert_eq!(ns.fields["type"], "shared object".into());
        assert_eq!(ns.fields["machine"], "ARM".into());
    }

    #[test]
    fn elf_truncated_header_errors() {
        let result = run(&ElfExtractor, &[0x7F, b'E', b'L', b'F', 2, 1]);
        assert!(result.is_err());
    }

    #[test]
    fn elf_classification_helpers() {
        assert_eq!(elf_machine(0xF3), "RISC-V");
        assert_eq!(elf_machine(0x9999), "other");
        assert_eq!(elf_type(4), "core dump");
        assert_eq!(elf_abi(9), "FreeBSD");
    }
}
