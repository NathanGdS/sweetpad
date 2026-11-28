//! Release helpers. Usage: cargo run -p xtask -- <keygen|sign|manifest>
//!
//! - `keygen --out <dir>`: writes `<dir>/update.key` (base64 secret) and prints only the
//!   public key. The secret never reaches stdout.
//! - `sign <file>`: signs with the base64 secret in `SWEETPAD_SIGNING_KEY`.
//! - `manifest --version <v> --repo <owner/name> --tag <tag> --setup <path>
//!   --signature <b64> --out <path>`: writes `latest.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use sweetpad_core::update::{
    PLATFORM_KEY, PlatformAsset, UpdateManifest, public_key_for, sha256_hex, sign_bytes,
};

const USAGE: &str = "usage: cargo run -p xtask -- <keygen --out <dir> | sign <file> | manifest --version <v> --repo <owner/name> --tag <tag> --setup <path> --signature <b64> --out <path> | icon [--out <path>]> ";

const ICON_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<()> {
    let (command, rest) = args.split_first().ok_or_else(|| anyhow!(USAGE))?;
    match command.as_str() {
        "keygen" => keygen(Path::new(&flag(rest, "--out")?)),
        "sign" => {
            let file = rest.first().ok_or_else(|| anyhow!(USAGE))?;
            let secret =
                std::env::var("SWEETPAD_SIGNING_KEY").context("SWEETPAD_SIGNING_KEY is not set")?;
            println!("{}", sign_file(Path::new(file), &secret)?);
            Ok(())
        }
        "manifest" => {
            let manifest = manifest_for_release(
                &flag(rest, "--version")?,
                &flag(rest, "--repo")?,
                &flag(rest, "--tag")?,
                Path::new(&flag(rest, "--setup")?),
                &flag(rest, "--signature")?,
                &rfc3339_utc(now_unix()),
            )?;
            let out = PathBuf::from(flag(rest, "--out")?);
            std::fs::write(
                &out,
                serde_json::to_string_pretty(&manifest)?
                    + "
",
            )
            .with_context(|| format!("writing {}", out.display()))?;
            println!("wrote {}", out.display());
            Ok(())
        }
        "icon" => {
            let out = flag(rest, "--out")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("assets/sweetpad.ico"));
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&out, generate_ico()?)
                .with_context(|| format!("writing {}", out.display()))?;
            println!("wrote {}", out.display());
            Ok(())
        }
        _ => bail!(USAGE),
    }
}

fn flag(args: &[String], name: &str) -> Result<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "missing {name}
{USAGE}"
            )
        })
}

fn keygen(out_dir: &Path) -> Result<()> {
    let path = out_dir.join("update.key");
    if path.exists() {
        bail!(
            "{} already exists; refusing to overwrite a release key",
            path.display()
        );
    }
    std::fs::create_dir_all(out_dir)?;
    let secret = new_secret()?;
    std::fs::write(
        &path,
        encode_secret(&secret)
            + "
",
    )?;
    let public = public_key_for(&secret);
    println!("secret written to {}", path.display());
    println!("public key (base64): {}", BASE64.encode(public));
    println!("public key (rust):   {}", rust_array(&public));
    Ok(())
}

fn new_secret() -> Result<[u8; 32]> {
    let mut secret = [0u8; 32];
    getrandom::getrandom(&mut secret).map_err(|e| anyhow!("no system randomness: {e}"))?;
    Ok(secret)
}

fn encode_secret(secret: &[u8; 32]) -> String {
    BASE64.encode(secret)
}

fn decode_secret(encoded: &str) -> Result<[u8; 32]> {
    let raw = BASE64
        .decode(encoded.trim())
        .map_err(|_| anyhow!("signing key is not valid base64"))?;
    raw.try_into()
        .map_err(|_| anyhow!("signing key must be 32 bytes"))
}

fn sign_file(path: &Path, encoded_secret: &str) -> Result<String> {
    let secret = decode_secret(encoded_secret)?;
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(sign_bytes(&bytes, &secret))
}

fn manifest_for_release(
    version: &str,
    repo: &str,
    tag: &str,
    setup: &Path,
    signature: &str,
    pub_date: &str,
) -> Result<UpdateManifest> {
    let bytes = std::fs::read(setup).with_context(|| format!("reading {}", setup.display()))?;
    let name = setup
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("setup path has no file name"))?;
    let asset = PlatformAsset {
        url: format!("https://github.com/{repo}/releases/download/{tag}/{name}"),
        sha256: sha256_hex(&bytes),
        signature: signature.trim().to_string(),
    };
    Ok(UpdateManifest {
        version: version.to_string(),
        notes: format!("https://github.com/{repo}/releases/tag/{tag}"),
        pub_date: pub_date.to_string(),
        platforms: BTreeMap::from([(PLATFORM_KEY.to_string(), asset)]),
    })
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `YYYY-MM-DDTHH:MM:SSZ` (Howard Hinnant's civil-from-days).
fn rfc3339_utc(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

fn rust_array(bytes: &[u8]) -> String {
    let parts: Vec<String> = bytes.iter().map(|b| format!("0x{b:02x}")).collect();
    format!("[{}]", parts.join(", "))
}

/// Renders the SweetPad multi-resolution `.ico` file (Dracula purple `#bd93f9` rounded
/// square with three white text lines).
fn generate_ico() -> Result<Vec<u8>> {
    let mut images = Vec::with_capacity(ICON_SIZES.len());
    for &size in &ICON_SIZES {
        images.push((size, render_icon_png(size)?));
    }
    let count = images.len() as u16;
    let mut out = Vec::new();
    // ICONDIR header: reserved (0), type (1 = icon), count.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + (images.len() as u32) * 16;
    for (size, png) in &images {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend_from_slice(&png);
    }
    Ok(out)
}

fn render_icon_png(size: u32) -> Result<Vec<u8>> {
    use tiny_skia::{Color, FillRule, Paint, Pixmap, Transform};
    let mut pixmap = Pixmap::new(size, size).ok_or_else(|| anyhow!("invalid icon size"))?;
    let s = size as f32;
    let mut bg = Paint::default();
    bg.set_color(Color::from_rgba8(0xbd, 0x93, 0xf9, 0xff));
    bg.anti_alias = true;
    let pad = (s * 0.06).floor();
    let bg_path = rounded_rect(pad, pad, s - 2.0 * pad, s - 2.0 * pad, s * 0.22)
        .ok_or_else(|| anyhow!("failed to build background path"))?;
    pixmap.fill_path(
        &bg_path,
        &bg,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let mut fg = Paint::default();
    fg.set_color(Color::from_rgba8(0xff, 0xff, 0xff, 0xff));
    fg.anti_alias = true;
    let x = s * 0.23;
    let h = (s * 0.09).max(1.5);
    let r = h * 0.5;
    for (y_frac, w_frac) in [(0.30, 0.54), (0.46, 0.54), (0.62, 0.36)] {
        if let Some(line) = rounded_rect(x, s * y_frac, s * w_frac, h, r) {
            pixmap.fill_path(&line, &fg, FillRule::Winding, Transform::identity(), None);
        }
    }
    pixmap
        .encode_png()
        .map_err(|e| anyhow!("encoding icon png: {e}"))
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    use tiny_skia::PathBuilder;
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweetpad_core::update::{PLATFORM_KEY, public_key_for, verify_installer};

    #[test]
    fn manifest_for_release_has_expected_url_and_sha() {
        let dir = tempfile::tempdir().unwrap();
        let setup = dir.path().join("sweetpad-1.2.0-windows-amd64-setup.exe");
        std::fs::write(&setup, "abc").unwrap();
        let m = manifest_for_release(
            "1.2.0",
            "NathanGdS/sweetpad",
            "v1.2.0",
            &setup,
            "SIG",
            "2026-11-27T00:00:00Z",
        )
        .unwrap();
        assert_eq!(m.version, "1.2.0");
        assert_eq!(m.pub_date, "2026-11-27T00:00:00Z");
        assert_eq!(
            m.notes,
            "https://github.com/NathanGdS/sweetpad/releases/tag/v1.2.0"
        );
        let asset = &m.platforms[PLATFORM_KEY];
        assert_eq!(
            asset.url,
            "https://github.com/NathanGdS/sweetpad/releases/download/v1.2.0/sweetpad-1.2.0-windows-amd64-setup.exe"
        );
        assert_eq!(
            asset.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(asset.signature, "SIG");
    }

    #[test]
    fn sign_then_verify_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let setup = dir.path().join("setup.exe");
        std::fs::write(&setup, b"installer bytes").unwrap();
        let secret = new_secret().unwrap();
        let encoded = encode_secret(&secret);
        let signature = sign_file(&setup, &encoded).unwrap();
        let m = manifest_for_release(
            "1.0.0",
            "NathanGdS/sweetpad",
            "v1.0.0",
            &setup,
            &signature,
            "x",
        )
        .unwrap();
        let bytes = std::fs::read(&setup).unwrap();
        assert_eq!(
            verify_installer(&bytes, &m.platforms[PLATFORM_KEY], &public_key_for(&secret)),
            Ok(())
        );
    }

    #[test]
    fn decode_secret_rejects_bad_input() {
        assert!(decode_secret("not base64!").is_err());
        assert!(decode_secret("AAAA").is_err(), "wrong length");
        let secret = [5u8; 32];
        assert_eq!(decode_secret(&encode_secret(&secret)).unwrap(), secret);
        assert_eq!(
            decode_secret(&format!(" {}\n", encode_secret(&secret))).unwrap(),
            secret,
            "trims whitespace from env/file values"
        );
    }

    #[test]
    fn rfc3339_formatting() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339_utc(1_795_741_261), "2026-11-27T01:01:01Z");
    }

    #[test]
    fn rust_array_literal() {
        assert_eq!(rust_array(&[1, 255]), "[0x01, 0xff]");
    }

    #[test]
    fn icon_has_all_sizes() {
        let ico = generate_ico().unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert_eq!(count, ICON_SIZES.len());
        let mut sizes = Vec::new();
        for i in 0..count {
            let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
            let w = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            let h = if entry[1] == 0 {
                256
            } else {
                u32::from(entry[1])
            };
            assert_eq!(w, h);
            let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let off = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            assert_eq!(&ico[off..off + 8], b"\x89PNG\r\n\x1a\n");
            assert!(off + len <= ico.len());
            sizes.push(w);
        }
        assert_eq!(sizes, ICON_SIZES);
    }
}
