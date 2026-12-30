//! Verify publisher metadata with the embedded Ed25519 public key.
//! JSON is signed as exact bytes. No reserialization enters verification.
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

const KEY: &[u8; 32] = include_bytes!("../update-key.pub");

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub payload: String,
    pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    pub files: Vec<File>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}
pub fn verify(bytes: &[u8], version: &str, filename: &str) -> Result<File, String> {
    verify_with_key(bytes, version, filename, KEY)
}
pub(super) fn verify_with_key(
    bytes: &[u8],
    version: &str,
    filename: &str,
    key: &[u8; 32],
) -> Result<File, String> {
    let fail = || "Не удалось подтвердить подпись обновления".to_owned();
    if bytes.len() > 128 * 1024 {
        return Err(fail());
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| fail())?;
    if envelope.payload.len() > 96000 || envelope.signature.len() != 88 {
        return Err(fail());
    }
    let payload = STANDARD.decode(envelope.payload).map_err(|_| fail())?;
    let signature = STANDARD.decode(envelope.signature).map_err(|_| fail())?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| fail())?;
    let signature = Signature::from_slice(&signature).map_err(|_| fail())?;
    key.verify_strict(&payload, &signature)
        .map_err(|_| fail())?;
    let manifest: Manifest = serde_json::from_slice(&payload).map_err(|_| fail())?;
    if manifest.schema != 1
        || manifest.version != version
        || manifest.files.is_empty()
        || manifest.files.len() > 16
    {
        return Err(fail());
    }
    let mut names = std::collections::HashSet::new();
    for file in &manifest.files {
        if file.name.len() > 160
            || file.name.is_empty()
            || !file
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
            || !names.insert(&file.name)
            || !(1024..=2 * 1024 * 1024 * 1024_u64).contains(&file.size)
            || file.sha256.len() != 64
            || !file.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(fail());
        }
    }
    manifest
        .files
        .into_iter()
        .find(|f| f.name == filename)
        .ok_or_else(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn exact_bytes_publisher_version_and_filename_are_bound() {
        let key = SigningKey::from_bytes(&[29; 32]);
        let payload = serde_json::to_vec(&Manifest {
            schema: 1,
            version: "2.1.0".into(),
            files: vec![File {
                name: "test.zip".into(),
                size: 1234,
                sha256: "ab".repeat(32),
            }],
        })
        .unwrap();
        let envelope = |payload: &[u8], signature: &[u8]| {
            serde_json::to_vec(&Envelope {
                payload: STANDARD.encode(payload),
                signature: STANDARD.encode(signature),
            })
            .unwrap()
        };
        let signature = key.sign(&payload).to_bytes();
        let bytes = envelope(&payload, &signature);
        let public = key.verifying_key().to_bytes();
        assert!(verify_with_key(&bytes, "2.1.0", "test.zip", &public).is_ok());
        assert!(verify_with_key(&bytes, "2.2.0", "test.zip", &public).is_err());
        assert!(verify_with_key(&bytes, "2.1.0", "other.zip", &public).is_err());
        assert!(verify(&bytes, "2.1.0", "test.zip").is_err());
        let mut changed = payload;
        changed.push(b' ');
        assert!(verify_with_key(
            &envelope(&changed, &signature),
            "2.1.0",
            "test.zip",
            &public
        )
        .is_err());
    }
}
