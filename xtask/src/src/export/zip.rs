//! A zip archive writer of the workspace's own, for the Windows export: no zip crate is in
//! the workspace, and the format is small. Every file is stored uncompressed, in the order
//! given, with the same fixed time ([`FIXED_TIME`], 1980-01-01 00:00, the first time a zip
//! holds), so the same files give the same bytes ([`write`] is checked twice in a test).

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

/// The same time as seconds since 1970, for archives that take an epoch (`SOURCE_DATE_EPOCH`
/// of an AppImage's squashfs).
pub const FIXED_EPOCH: u64 = 315_532_800;

/// The time every entry of an archive carries: the earliest a zip can hold, so no archive
/// says when it was made. DOS date (`((y - 1980) << 9) | (m << 5) | d`) and time
/// (`(h << 11) | (min << 5) | (s / 2)`).
pub const FIXED_TIME: (u16, u16) = (0x0021, 0x0000);

/// Most entries an archive holds: the end record counts them in 16 bits.
pub const MAX_ENTRIES: usize = 65_535;
/// Most bytes of one file and of the whole archive: every size is 32 bits (no zip64).
pub const MAX_BYTES: u64 = u32::MAX as u64;
/// The mode of a file in an archive, as `appimage` writes them: read-only for everyone.
pub const FILE_MODE: u32 = 0o100644;

/// The CRC-32 of a file's bytes (IEEE 802.3, the polynomial of zip, PNG and gzip): a table
/// made once, then a byte at a time.
pub fn crc32(bytes: &[u8]) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (i, cell) in table.iter_mut().enumerate() {
            let mut crc = i as u32;
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    0xEDB8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
            *cell = crc;
        }
        table
    });
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        let index = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = table.get(index).copied().unwrap_or(0) ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// One file of an archive: its name (`/` between parts, a plain relative path) and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

/// The archive of `entries`, in the order given, as the bytes of a `.zip` file. Refused, naming
/// the entry: a path that is not plain and relative (a leading `/`, `..`, a backslash, an
/// empty part), more entries than [`MAX_ENTRIES`], and a file or an archive over
/// [`MAX_BYTES`].
pub fn archive(entries: &[Entry]) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    if entries.len() > MAX_ENTRIES {
        return Err(format!(
            "the archive holds {} files; a zip holds at most 65 535",
            entries.len()
        ));
    }
    for entry in entries {
        check_name(&entry.name)?;
        if entry.data.len() as u64 > MAX_BYTES {
            return Err(format!(
                "`{}` is over 4 GiB; a zip without zip64 holds less",
                entry.name
            ));
        }
        let offset = u32::try_from(out.len()).map_err(|_| {
            format!(
                "`{}` does not fit: the archive is over 4 GiB, and a zip without zip64 holds \
                 less",
                entry.name
            )
        })?;
        let size = u32::try_from(entry.data.len()).unwrap_or(u32::MAX);
        let crc = crc32(&entry.data);
        let name = entry.name.as_bytes();
        let name_len = u16::try_from(name.len())
            .map_err(|_| format!("`{}` has a name over 65 535 bytes", entry.name))?;
        // Local file header.
        out.write_all(&0x0403_4b50u32.to_le_bytes())
            .and_then(|()| out.write_all(&20u16.to_le_bytes()))
            .and_then(|()| out.write_all(&0x0800u16.to_le_bytes()))
            .and_then(|()| out.write_all(&0u16.to_le_bytes()))
            .and_then(|()| out.write_all(&FIXED_TIME.1.to_le_bytes()))
            .and_then(|()| out.write_all(&FIXED_TIME.0.to_le_bytes()))
            .and_then(|()| out.write_all(&crc.to_le_bytes()))
            .and_then(|()| out.write_all(&size.to_le_bytes()))
            .and_then(|()| out.write_all(&size.to_le_bytes()))
            .and_then(|()| out.write_all(&name_len.to_le_bytes()))
            .and_then(|()| out.write_all(&0u16.to_le_bytes()))
            .and_then(|()| out.write_all(name))
            .and_then(|()| out.write_all(&entry.data))
            .map_err(|e| format!("the archive could not be made: {e}"))?;
        // Central directory header.
        central
            .write_all(&0x0201_4b50u32.to_le_bytes())
            .and_then(|()| central.write_all(&((3u16 << 8) | 20).to_le_bytes()))
            .and_then(|()| central.write_all(&20u16.to_le_bytes()))
            .and_then(|()| central.write_all(&0x0800u16.to_le_bytes()))
            .and_then(|()| central.write_all(&0u16.to_le_bytes()))
            .and_then(|()| central.write_all(&FIXED_TIME.1.to_le_bytes()))
            .and_then(|()| central.write_all(&FIXED_TIME.0.to_le_bytes()))
            .and_then(|()| central.write_all(&crc.to_le_bytes()))
            .and_then(|()| central.write_all(&size.to_le_bytes()))
            .and_then(|()| central.write_all(&size.to_le_bytes()))
            .and_then(|()| central.write_all(&name_len.to_le_bytes()))
            .and_then(|()| central.write_all(&0u16.to_le_bytes()))
            .and_then(|()| central.write_all(&0u16.to_le_bytes()))
            .and_then(|()| central.write_all(&0u16.to_le_bytes()))
            .and_then(|()| central.write_all(&0u16.to_le_bytes()))
            .and_then(|()| central.write_all(&(FILE_MODE << 16).to_le_bytes()))
            .and_then(|()| central.write_all(&offset.to_le_bytes()))
            .and_then(|()| central.write_all(name))
            .map_err(|e| format!("the archive could not be made: {e}"))?;
    }
    let count = u16::try_from(entries.len()).unwrap_or(u16::MAX);
    let central_size = u32::try_from(central.len())
        .map_err(|_| "the archive's directory does not fit in a zip without zip64".to_owned())?;
    let central_offset = u32::try_from(out.len())
        .map_err(|_| "the archive is over 4 GiB; a zip without zip64 holds less".to_owned())?;
    out.extend_from_slice(&central);
    out.write_all(&0x0605_4b50u32.to_le_bytes())
        .and_then(|()| out.write_all(&0u16.to_le_bytes()))
        .and_then(|()| out.write_all(&0u16.to_le_bytes()))
        .and_then(|()| out.write_all(&count.to_le_bytes()))
        .and_then(|()| out.write_all(&count.to_le_bytes()))
        .and_then(|()| out.write_all(&central_size.to_le_bytes()))
        .and_then(|()| out.write_all(&central_offset.to_le_bytes()))
        .and_then(|()| out.write_all(&0u16.to_le_bytes()))
        .map_err(|e| format!("the archive could not be made: {e}"))?;
    Ok(out)
}

/// Writes the archive of `entries` to `out`, a new file (read-only, [`FILE_MODE`] of the
/// filesystem aside: `write_file` of `appimage` sets the mode).
pub fn write(entries: &[Entry], out: &Path) -> Result<(), String> {
    let bytes = archive(entries)?;
    std::fs::write(out, bytes).map_err(|e| format!("Could not write `{}`: {e}.", out.display()))?;
    Ok(())
}

/// Whether `name` is a plain relative path: no leading `/`, no `..`, no `.` part, no empty
/// part, no backslash, not empty.
fn check_name(name: &str) -> Result<(), String> {
    let plain = "a plain relative path inside the archive, with `/` between its parts";
    if name.is_empty()
        || name.starts_with('/')
        || name.ends_with('/')
        || name.contains('\\')
        || name
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(format!("`{name}` is not {plain}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry as the reader below reads it back.
    #[derive(Debug, PartialEq, Eq)]
    struct Read {
        name: String,
        data: Vec<u8>,
        crc: u32,
        time: (u16, u16),
        mode: u32,
    }

    /// Reads an archive back with a reader of its own, to check what [`archive`] wrote: every
    /// entry's name, bytes, CRC, time and the mode, read from the central directory and the
    /// local headers.
    fn read(bytes: &[u8]) -> Vec<Read> {
        let u16at = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let u32at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        // The end record is the last 22 bytes: no comment is written.
        let end = bytes.len() - 22;
        assert_eq!(u32at(end), 0x0605_4b50, "no end record");
        let count = u16at(end + 10) as usize;
        let central_offset = u32at(end + 16) as usize;
        assert_eq!(u16at(end + 4), 0, "one disk");
        assert_eq!(u16at(end + 20), 0, "no comment");
        let mut out = Vec::new();
        let mut at = central_offset;
        for _ in 0..count {
            assert_eq!(u32at(at), 0x0201_4b50, "no central header at {at}");
            let flags = u16at(at + 8);
            assert_eq!(flags & 0x0800, 0x0800, "the name is UTF-8");
            assert_eq!(u16at(at + 10), 0, "stored");
            let time = (u16at(at + 14), u16at(at + 12));
            let crc = u32at(at + 16);
            let size = u32at(at + 20) as usize;
            assert_eq!(u32at(at + 24) as usize, size, "the sizes of a stored file");
            let name_len = u16at(at + 28) as usize;
            assert_eq!(u16at(at + 30), 0, "no extra field");
            assert_eq!(u16at(at + 32), 0, "no comment");
            let mode = u32at(at + 38) >> 16;
            assert_eq!(u32at(at + 38) & 0xFFFF, 0, "no DOS attributes");
            let local = u32at(at + 42) as usize;
            let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).unwrap();
            // The local header says the same.
            assert_eq!(u32at(local), 0x0403_4b50, "no local header");
            assert_eq!(u16at(local + 6), flags);
            assert_eq!((u16at(local + 12), u16at(local + 10)), time);
            assert_eq!(u32at(local + 14), crc);
            assert_eq!(u16at(local + 26) as usize, name_len);
            assert_eq!(u16at(local + 28), 0, "no extra field");
            let data = bytes[local + 30 + name_len..local + 30 + name_len + size].to_vec();
            assert_eq!(crc32(&data), crc, "the CRC of what was stored");
            out.push(Read {
                name,
                data,
                crc,
                time,
                mode,
            });
            at += 46 + name_len;
        }
        assert_eq!(at, end, "the central directory runs to the end record");
        out
    }

    #[test]
    fn the_crc_is_the_standard_one() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
        assert_eq!(crc32(&[0xFF; 32]), 0xFF6C_AB0B);
    }

    #[test]
    fn an_archive_round_trips_through_a_reader_of_its_own() {
        let entries = vec![
            Entry {
                name: "game.gamecraft.json".into(),
                data: b"{\"gamecraft_game\": 1}".to_vec(),
            },
            Entry {
                name: "game/skirmish/pack.json".into(),
                data: vec![0, 1, 2, 255, 254, 0, 0],
            },
            Entry {
                name: "credits.txt".into(),
                data: Vec::new(),
            },
        ];
        let bytes = archive(&entries).unwrap();
        let back = read(&bytes);
        // Per file a local header and a central one (30 + 46), its name twice and its bytes;
        // then the end record.
        let expected: usize = entries
            .iter()
            .map(|e| 76 + 2 * e.name.len() + e.data.len())
            .sum::<usize>()
            + 22;
        assert_eq!(bytes.len(), expected, "{bytes:?}");
        assert_eq!(back.len(), 3);
        for (want, got) in entries.iter().zip(&back) {
            assert_eq!(&want.name, &got.name);
            assert_eq!(&want.data, &got.data);
            assert_eq!(got.time, FIXED_TIME);
            assert_eq!(got.mode, FILE_MODE);
        }
    }

    #[test]
    fn the_same_entries_give_the_same_bytes_and_the_order_is_kept() {
        let entries = |first: bool| {
            let mut v = vec![
                Entry {
                    name: "b.txt".into(),
                    data: b"b".to_vec(),
                },
                Entry {
                    name: "a.txt".into(),
                    data: b"a".to_vec(),
                },
            ];
            if !first {
                v.swap(0, 1);
            }
            v
        };
        assert_eq!(
            archive(&entries(true)).unwrap(),
            archive(&entries(true)).unwrap()
        );
        assert_ne!(
            archive(&entries(true)).unwrap(),
            archive(&entries(false)).unwrap()
        );
        let empty = archive(&[]).unwrap();
        assert_eq!(empty.len(), 22, "an archive of nothing is its end record");
    }

    #[test]
    fn a_name_that_leaves_the_archive_is_refused() {
        for name in [
            "", "/abs", "../up", "a/../b", "a//b", "a/./b", "a\\b", "dir/",
        ] {
            let e = archive(&[Entry {
                name: name.into(),
                data: Vec::new(),
            }])
            .expect_err(name);
            assert!(
                e.contains(name) || e.contains("is not a plain"),
                "{name}: {e}"
            );
        }
        let many = vec![
            Entry {
                name: "a".into(),
                data: Vec::new(),
            };
            MAX_ENTRIES + 1
        ];
        assert!(archive(&many).unwrap_err().contains("65 535"));
        // (A file over 4 GiB is refused by its length alone; none is made in a test.)
    }

    #[test]
    fn unzip_reads_what_was_written() {
        let Some(unzip) = crate::appimage::find_program("unzip") else {
            eprintln!("unzip is not on PATH: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("xtask-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let entries = vec![
            Entry {
                name: "game.gamecraft.json".into(),
                data: b"{}".to_vec(),
            },
            Entry {
                name: "game/worlds/v/layers/main.json".into(),
                data: b"{\"gamecraft_layer\": 1, \"entities\": []}\n".to_vec(),
            },
        ];
        let path = dir.join("out.zip");
        write(&entries, &path).unwrap();
        let out = std::process::Command::new(&unzip)
            .arg("-t")
            .arg(&path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}");
        assert!(text.contains("No errors detected"), "{text}");
        let out = std::process::Command::new(unzip)
            .args([
                "-p",
                &path.display().to_string(),
                "game/worlds/v/layers/main.json",
            ])
            .output()
            .unwrap();
        assert_eq!(out.stdout, entries[1].data);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
