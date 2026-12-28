// What Windows shows about a program (Properties > Details): who made it, and which version. Programs that say nothing about
// themselves look more suspicious to virus scanners. An object file with this is written here, because not every C compiler
// brings a program that can do it (windres, rc). build.rs of this crate uses this file too, for `scepter.exe` itself.

/// A piece of a version resource: its length, the length of its value, whether that is text, its name, the value, more pieces.
fn piece(name: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 2];
    let length = if text { value.len() / 2 } else { value.len() };
    out.extend((length as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(wide(name));
    pad(&mut out);
    out.extend(value);
    for p in inside {
        pad(&mut out);
        out.extend(p);
    }
    let all = out.len() as u16;
    out[..2].copy_from_slice(&all.to_le_bytes());
    out
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// `version`: `0.6.0` or `0.6.0-rc.1`. `texts`: names that Windows knows, such as `ProductName`.
fn version_info(version: &str, texts: &[(&str, &str)]) -> Vec<u8> {
    let plain = version.split('-').next().unwrap_or("");
    let mut n = plain.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    let (high, low) = (next() << 16 | next(), next() << 16);
    // VS_FIXEDFILEINFO: a mark, the version of this structure, both versions, then: a program for Windows
    let fixed = [
        0xfeef_04bd,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3f,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ];
    let fixed: Vec<u8> = fixed.iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    let texts: Vec<_> = texts
        .iter()
        .map(|(name, value)| piece(name, true, &wide(value), &[]))
        .collect();
    // English, in UTF-16
    let table = piece("040904b0", true, &[], &texts);
    let texts = piece("StringFileInfo", true, &[], &[table]);
    let language = piece("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[]);
    let languages = piece("VarFileInfo", true, &[], &[language]);
    piece("VS_VERSION_INFO", false, &fixed, &[texts, languages])
}

/// An object file for the linker, or None for a processor that Windows does not run on.
pub fn object(arch: &str, version: &str, texts: &[(&str, &str)]) -> Option<Vec<u8>> {
    // The kind of machine, and of an address that counts from the start of the program
    let (machine, relative): (u16, u16) = match arch {
        "x86_64" => (0x8664, 3),
        "aarch64" => (0xaa64, 2),
        _ => return None,
    };
    let info = version_info(version, texts);
    // Three folders in each other, with one thing in each: the kind (16 is a version), the number, the language
    let mut section: Vec<u8> = Vec::new();
    for (id, next) in [
        (16u32, 0x8000_0000u32 | 24),
        (1, 0x8000_0000 | 48),
        (0x409, 72),
    ] {
        section.extend([0; 14]);
        section.extend(1u16.to_le_bytes());
        section.extend(id.to_le_bytes());
        section.extend(next.to_le_bytes());
    }
    section.extend(88u32.to_le_bytes()); // where it is; the linker adds the place of the section
    section.extend((info.len() as u32).to_le_bytes());
    section.extend([0; 8]);
    section.extend(info);
    section.resize(section.len().next_multiple_of(8), 0);

    let size = section.len() as u32;
    let start = 60; // after the two headers
    let relocation = start + size;
    let symbols = relocation + 10;
    let mut out: Vec<u8> = Vec::new();
    out.extend(machine.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(symbols.to_le_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(b".rsrc\0\0\0");
    for v in [0, 0, size, start, relocation, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(0x4030_0040u32.to_le_bytes()); // data that can be read, at a multiple of 4
    out.extend(section);
    out.extend(72u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(relative.to_le_bytes());
    // The name of the section as a symbol, and its size
    out.extend(b".rsrc\0\0\0");
    out.extend([0; 4]);
    out.extend(1u16.to_le_bytes());
    out.extend([0, 0, 3, 1]);
    out.extend(size.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend([0; 12]);
    out.extend(4u32.to_le_bytes()); // no long names
    Some(out)
}

/// The same as a `.res` file, which the linker of Microsoft takes.
#[allow(dead_code)] // only build.rs needs it
pub fn res(version: &str, texts: &[(&str, &str)]) -> Vec<u8> {
    let info = version_info(version, texts);
    let mut out = Vec::new();
    // The first entry is empty: it is the mark of this kind of file.
    for (size, kind, name, flags, language) in [
        (0, 0u16, 0u16, 0u16, 0u16),
        (info.len() as u32, 16, 1, 0x30, 0x409),
    ] {
        out.extend(size.to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for id in [kind, name] {
            out.extend(0xffffu16.to_le_bytes());
            out.extend(id.to_le_bytes());
        }
        out.extend([0; 4]);
        out.extend(flags.to_le_bytes());
        out.extend(language.to_le_bytes());
        out.extend([0; 8]);
    }
    out.extend(info);
    pad(&mut out);
    out
}
