use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::fs;

fn decode(value: &str) -> String {
    String::from_utf8(STANDARD.decode(value.trim()).unwrap()).unwrap()
}

#[test]
#[ignore = "run after building the signed NSIS installer"]
fn verify_release_signature() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let file = format!("target/release/bundle/nsis/NovaShell_{version}_x64-setup.exe");
    let key = PublicKey::decode(&decode(
        config["plugins"]["updater"]["pubkey"].as_str().unwrap(),
    ))
    .unwrap();
    let signature =
        Signature::decode(&decode(&fs::read_to_string(format!("{file}.sig")).unwrap())).unwrap();
    let mut bytes = fs::read(file).unwrap();
    key.verify(&bytes, &signature, true).unwrap();
    assert!(signature
        .trusted_comment()
        .split('\t')
        .any(|field| field == format!("version:{version}")));
    bytes[0] ^= 1;
    assert!(key.verify(&bytes, &signature, true).is_err());
}
