//! Update manifest (`latest.json`) parsing and installer verification.
//!
//! The release workflow publishes `latest.json` next to a signed installer. The app
//! downloads only from this repository's release downloads, and installs only after the
//! sha256 and the ed25519 signature (made with the release key) both match.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PLATFORM_KEY: &str = "windows-x86_64";
pub const MANIFEST_URL: &str =
    "https://github.com/NathanGdS/sweetpad/releases/latest/download/latest.json";
pub const DOWNLOAD_PREFIX: &str = "https://github.com/NathanGdS/sweetpad/releases/download/";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub platforms: BTreeMap<String, PlatformAsset>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub sha256: String,
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    Manifest(String),
    NoAssetForPlatform,
    ForeignUrl(String),
    ChecksumMismatch,
    BadSignature,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::Manifest(e) => write!(f, "The update information is not valid: {e}"),
            UpdateError::NoAssetForPlatform => {
                f.write_str("The new version has no Windows installer.")
            }
            UpdateError::ForeignUrl(url) => {
                write!(f, "The update points to an unexpected address: {url}")
            }
            UpdateError::ChecksumMismatch => {
                f.write_str("The downloaded installer is damaged (checksum mismatch).")
            }
            UpdateError::BadSignature => {
                f.write_str("The downloaded installer is not signed by SweetPad (bad signature).")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

pub fn parse_manifest(json: &str) -> Result<UpdateManifest, UpdateError> {
    serde_json::from_str(json).map_err(|e| UpdateError::Manifest(e.to_string()))
}

/// Whether `candidate` should be offered to a user on `current`. Dev builds ("0.0.0")
/// never update, and pre-releases are never offered.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let (Ok(current), Ok(candidate)) = (
        semver::Version::parse(current),
        semver::Version::parse(candidate),
    ) else {
        return false;
    };
    current != semver::Version::new(0, 0, 0) && candidate.pre.is_empty() && candidate > current
}

/// The Windows asset, refusing any download that isn't this repo's release of exactly
/// the manifest's version: the installer signature covers only the bytes, so this keeps an
/// older signed installer from being offered under a newer version (a downgrade).
pub fn asset_for_platform(manifest: &UpdateManifest) -> Result<&PlatformAsset, UpdateError> {
    let asset = manifest
        .platforms
        .get(PLATFORM_KEY)
        .ok_or(UpdateError::NoAssetForPlatform)?;
    let release = format!("{DOWNLOAD_PREFIX}v{}/", manifest.version);
    if !asset.url.starts_with(&release) {
        return Err(UpdateError::ForeignUrl(asset.url.clone()));
    }
    Ok(asset)
}

/// Release pages of this repository; the manifest's `notes` link is opened only if it is
/// one of them.
pub const RELEASES_PAGE_PREFIX: &str = "https://github.com/NathanGdS/sweetpad/releases";

/// Whether `url` is safe to open as release notes.
pub fn is_release_page(url: &str) -> bool {
    url.strip_prefix(RELEASES_PAGE_PREFIX)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Checks the sha256 first (cheap, catches damage), then the ed25519 signature.
pub fn verify_installer(
    bytes: &[u8],
    asset: &PlatformAsset,
    public_key: &[u8; 32],
) -> Result<(), UpdateError> {
    if !sha256_hex(bytes).eq_ignore_ascii_case(asset.sha256.trim()) {
        return Err(UpdateError::ChecksumMismatch);
    }
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| UpdateError::BadSignature)?;
    let raw = BASE64
        .decode(asset.signature.trim())
        .map_err(|_| UpdateError::BadSignature)?;
    let signature = Signature::from_slice(&raw).map_err(|_| UpdateError::BadSignature)?;
    key.verify_strict(bytes, &signature)
        .map_err(|_| UpdateError::BadSignature)
}

/// Base64 ed25519 signature of `bytes` (used by `xtask sign` in CI).
pub fn sign_bytes(bytes: &[u8], secret: &[u8; 32]) -> String {
    BASE64.encode(SigningKey::from_bytes(secret).sign(bytes).to_bytes())
}

/// The public half of a signing key.
pub fn public_key_for(secret: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: [u8; 32] = [7u8; 32];

    fn manifest_json(url: &str, sha: &str, sig: &str) -> String {
        format!(
            r#"{{"version":"1.2.0","notes":"https://example/notes","pub_date":"2026-11-27T00:00:00Z",
               "platforms":{{"windows-x86_64":{{"url":"{url}","sha256":"{sha}","signature":"{sig}"}}}}}}"#
        )
    }

    fn good_asset(bytes: &[u8]) -> PlatformAsset {
        PlatformAsset {
            url: format!("{DOWNLOAD_PREFIX}v1.2.0/sweetpad-1.2.0-windows-amd64-setup.exe"),
            sha256: sha256_hex(bytes),
            signature: sign_bytes(bytes, &SECRET),
        }
    }

    #[test]
    fn is_newer_table() {
        let cases = [
            ("0.1.0", "0.1.1", true),
            ("0.1.1", "0.1.1", false),
            ("0.2.0", "0.1.9", false),
            ("0.0.0", "9.9.9", false),
            ("0.1.0", "0.2.0-beta.1", false),
            ("0.1.0-beta.1", "0.1.0", true),
            ("x", "1.0.0", false),
            ("1.0.0", "y", false),
            ("1.9.0", "1.10.0", true),
        ];
        for (current, candidate, want) in cases {
            assert_eq!(
                is_newer(current, candidate),
                want,
                "{current} -> {candidate}"
            );
        }
    }

    #[test]
    fn parses_manifest() {
        let m = parse_manifest(&manifest_json("u", "s", "g")).unwrap();
        assert_eq!(m.version, "1.2.0");
        assert_eq!(m.platforms[PLATFORM_KEY].url, "u");
        assert!(matches!(parse_manifest("{"), Err(UpdateError::Manifest(_))));
    }

    #[test]
    fn missing_platform() {
        let m = parse_manifest(r#"{"version":"1.0.0","notes":"","pub_date":"","platforms":{}}"#)
            .unwrap();
        assert_eq!(
            asset_for_platform(&m).unwrap_err(),
            UpdateError::NoAssetForPlatform
        );
    }

    #[test]
    fn accepts_release_download_url() {
        let url = format!("{DOWNLOAD_PREFIX}v1.2.0/x.exe");
        let m = parse_manifest(&manifest_json(&url, "s", "g")).unwrap();
        assert_eq!(asset_for_platform(&m).unwrap().url, url);
    }

    #[test]
    fn rejects_an_installer_from_another_release() {
        // An older signed installer offered under a newer version number (a downgrade).
        let url = format!("{DOWNLOAD_PREFIX}v0.1.0/sweetpad-0.1.0-windows-amd64-setup.exe");
        let m = parse_manifest(&manifest_json(&url, "s", "g")).unwrap();
        assert_eq!(
            asset_for_platform(&m).unwrap_err(),
            UpdateError::ForeignUrl(url)
        );
    }

    #[test]
    fn only_this_repos_release_pages_are_opened() {
        assert!(is_release_page(
            "https://github.com/NathanGdS/sweetpad/releases/tag/v1.2.0"
        ));
        for url in [
            "https://example/notes",
            "file:///C:/Windows/System32/calc.exe",
            "https://github.com/NathanGdS/sweetpad-evil/releases/tag/v1",
            "http://github.com/NathanGdS/sweetpad/releases/tag/v1",
            "",
        ] {
            assert!(!is_release_page(url), "{url}");
        }
    }

    #[test]
    fn rejects_foreign_download_url() {
        for url in [
            "https://evil.example/x.exe",
            "http://github.com/NathanGdS/sweetpad/releases/download/v1/x.exe",
            "https://github.com/NathanGdS/sweetpad-evil/releases/download/v1/x.exe",
        ] {
            let m = parse_manifest(&manifest_json(url, "s", "g")).unwrap();
            assert_eq!(
                asset_for_platform(&m).unwrap_err(),
                UpdateError::ForeignUrl(url.into()),
                "{url}"
            );
        }
    }

    #[test]
    fn verify_ok() {
        let bytes = b"installer bytes";
        let asset = good_asset(bytes);
        assert_eq!(
            verify_installer(bytes, &asset, &public_key_for(&SECRET)),
            Ok(())
        );
        let upper = PlatformAsset {
            sha256: asset.sha256.to_uppercase(),
            ..asset
        };
        assert_eq!(
            verify_installer(bytes, &upper, &public_key_for(&SECRET)),
            Ok(())
        );
    }

    #[test]
    fn checksum_mismatch() {
        let asset = good_asset(b"original");
        assert_eq!(
            verify_installer(b"tampered", &asset, &public_key_for(&SECRET)),
            Err(UpdateError::ChecksumMismatch)
        );
    }

    #[test]
    fn bad_signature_wrong_key() {
        let bytes = b"installer";
        let asset = good_asset(bytes);
        assert_eq!(
            verify_installer(bytes, &asset, &public_key_for(&[9u8; 32])),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn bad_signature_garbage_base64() {
        let bytes = b"installer";
        let asset = PlatformAsset {
            signature: "!!not base64!!".into(),
            ..good_asset(bytes)
        };
        assert_eq!(
            verify_installer(bytes, &asset, &public_key_for(&SECRET)),
            Err(UpdateError::BadSignature)
        );
        let short = PlatformAsset {
            signature: "AAAA".into(),
            ..good_asset(bytes)
        };
        assert_eq!(
            verify_installer(bytes, &short, &public_key_for(&SECRET)),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn signature_over_other_bytes_fails() {
        let asset = PlatformAsset {
            signature: sign_bytes(b"other", &SECRET),
            ..good_asset(b"real")
        };
        assert_eq!(
            verify_installer(b"real", &asset, &public_key_for(&SECRET)),
            Err(UpdateError::BadSignature)
        );
    }
}
