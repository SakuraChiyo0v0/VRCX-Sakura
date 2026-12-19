//! Filesystem observations are independent of the game account and cannot prove a cache hit.
use sha2::{Digest, Sha256};

pub mod catalog;
pub mod cleanup;
pub mod downloads;
pub mod scan;
pub mod stage;

pub fn asset_id(file_id: &str, variant: &str) -> String {
    let digest = Sha256::new()
        .chain_update(file_id)
        .chain_update(variant)
        .finalize();
    hex::encode_upper(&digest[..8])
}

/// Windows security worlds use the first and last little-endian words.
/// Retain the full directory key for other formats (notably avatar resources).
pub fn asset_version(file_version: i32, variant_version: i32) -> String {
    let mut bytes = [0_u8; 16];
    bytes[..4].copy_from_slice(&variant_version.to_le_bytes());
    bytes[12..].copy_from_slice(&file_version.to_le_bytes());
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_security_key_uses_both_ends_of_the_hash() {
        assert_eq!(
            asset_version(19, 1795446179),
            "a355046b000000000000000013000000"
        );
        assert_eq!(
            asset_version(19, 1797270096),
            "502a206b000000000000000013000000"
        );
        assert_eq!(
            asset_version(32, 1796787815),
            "67ce186b000000000000000020000000"
        );
        assert_eq!(asset_id("file_sample-0", "security"), "B0AB5102509D4590");
        assert_ne!(asset_id("file_one", "security"), asset_id("file_one", ""));
    }
}
