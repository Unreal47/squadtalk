use std::env;
use std::fs;

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = env::args().collect();
    let index = args.iter().position(|arg| arg == name)?;
    args.get(index + 1).cloned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn main() -> Result<(), String> {
    if env::args().any(|arg| arg == "--generate-key") {
        let seed = net::random_bytes::<32>().map_err(|error| error.to_string())?;
        let signing_key = SigningKey::from_bytes(&seed);
        if let Some(private_output) = arg("--private-output") {
            fs::write(&private_output, hex(signing_key.to_bytes().as_ref()))
                .map_err(|error| error.to_string())?;
        }
        if let Some(public_output) = arg("--public-output") {
            fs::write(&public_output, hex(signing_key.verifying_key().as_bytes()))
                .map_err(|error| error.to_string())?;
        }
        println!("{}", hex(signing_key.verifying_key().as_bytes()));
        return Ok(());
    }

    if env::args().any(|arg| arg == "--verify") {
        let public_key = arg("--public-key").ok_or("missing --public-key")?;
        let file = arg("--file").ok_or("missing --file")?;
        let signature = arg("--signature").ok_or("missing --signature")?;
        let bytes = fs::read(file).map_err(|error| error.to_string())?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let mut payload = b"squadtalk-update-v1:".to_vec();
        payload.extend_from_slice(digest.as_bytes());
        let signature = fs::read_to_string(signature)
            .map_err(|error| error.to_string())?;
        net::verify_ed25519_signature(&public_key, &payload, signature.trim())
            .map_err(|error| format!("signature verification failed: {error}"))?;
        println!("SIGNATURE_VALID");
        return Ok(());
    }

    let seed_hex = if let Some(seed_file) = arg("--seed-file") {
        fs::read_to_string(seed_file)
            .map_err(|error| error.to_string())?
            .trim()
            .to_string()
    } else {
        arg("--seed").ok_or("missing --seed or --seed-file")?
    };
    let file = arg("--file").ok_or("missing --file")?;
    let output = arg("--output").ok_or("missing --output")?;
    let seed = net::hex_decode(&seed_hex).map_err(|_| "invalid private key seed")?;
    let seed: [u8; 32] = seed.try_into().map_err(|_| "invalid private key seed length")?;
    let signing_key = SigningKey::from_bytes(&seed);
    let bytes = fs::read(file).map_err(|error| error.to_string())?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let mut payload = b"squadtalk-update-v1:".to_vec();
    payload.extend_from_slice(digest.as_bytes());
    let signature = signing_key.sign(&payload);
    fs::write(output, hex(signature.to_bytes().as_ref()))
        .map_err(|error| error.to_string())?;
    Ok(())
}
