//! Ajoute au programme son icône, préparée par `outils/icone.py`, et sa fiche d'identité avec le numéro de version de `Cargo.toml`.

use std::path::Path;

/// Bloc d'une fiche de version : longueur, longueur de la valeur, genre, nom, valeur, puis les blocs contenus.
fn block(name: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend((if text { value.len() / 2 } else { value.len() } as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16(name));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let length = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&length);
    out
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    let var = |name: &str| std::env::var(name).unwrap();
    let version = var("CARGO_PKG_VERSION");
    let part = |name: &str| var(name).parse::<u32>().unwrap();
    let (high, low) = (part("CARGO_PKG_VERSION_MAJOR") << 16 | part("CARGO_PKG_VERSION_MINOR"), part("CARGO_PKG_VERSION_PATCH") << 16);
    let fixed: Vec<u8> = [0xfeef_04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    let texts = [("CompanyName", "Luciole"), ("FileDescription", "Luciole"), ("FileVersion", &version), ("InternalName", "Luciole"), ("OriginalFilename", "Luciole.exe"), ("ProductName", "Luciole"), ("ProductVersion", &version)];
    let strings: Vec<_> = texts.iter().map(|(name, value)| block(name, &utf16(value), true, &[])).collect();
    // Français, Unicode.
    let card = block("VS_VERSION_INFO", &fixed, false, &[
        block("StringFileInfo", &[], true, &[block("040c04b0", &[], true, &strings)]),
        block("VarFileInfo", &[], true, &[block("Translation", &[0x0c, 0x04, 0xb0, 0x04], false, &[])]),
    ]);

    println!("cargo:rerun-if-changed=assets/icone.res");
    println!("cargo:rerun-if-changed=build.rs");
    let mut res = std::fs::read(Path::new(&var("CARGO_MANIFEST_DIR")).join("assets/icone.res")).unwrap();
    for field in [card.len() as u32, 32, 0x0010_ffff, 0x0001_ffff, 0, 0x040c_1030, 0, 0] {
        res.extend(field.to_le_bytes());
    }
    res.extend(card);
    pad(&mut res);
    let out = Path::new(&var("OUT_DIR")).join("luciole.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
