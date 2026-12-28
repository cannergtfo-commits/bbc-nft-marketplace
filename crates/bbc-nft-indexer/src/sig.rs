//! BBC ML-DSA-65 signature verification and address derivation.
//!
//! Matches `bbc-crypto`:
//! * address = tagged SHA3-256(`BBC/v1/address`, scheme_id ‖ public_key)
//! * signatures use FIPS 204 context strings
//! * ML-DSA-65 is dual-verified with RustCrypto `ml-dsa` and `libcrux-ml-dsa`

use crate::codec::tagged_hash;
use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};

/// ML-DSA-65 public key length (FIPS 204).
pub const ML_DSA_65_PK_LEN: usize = 1952;
/// ML-DSA-65 signature length (FIPS 204).
pub const ML_DSA_65_SIG_LEN: usize = 3309;
/// Scheme id for ML-DSA-65.
pub const ML_DSA_65_SCHEME_ID: u8 = 1;
/// Wallet `signMessage` context used by Blazar Wallet.
pub const WALLET_MESSAGE_CONTEXT: &[u8] = b"BBC/v1/wallet-message";

/// Derive the 32-byte BBC identity of an ML-DSA-65 public key.
pub fn address_from_ml_dsa_pk(pk: &[u8]) -> Result<[u8; 32], String> {
    if pk.len() != ML_DSA_65_PK_LEN {
        return Err("bad public key length".to_string());
    }
    Ok(tagged_hash("BBC/v1/address", &[&[ML_DSA_65_SCHEME_ID], pk]))
}

/// Dual-verify an ML-DSA-65 signature over `msg` with FIPS 204 context `ctx`.
pub fn verify_ml_dsa_65(pk: &[u8], msg: &[u8], ctx: &[u8], sig: &[u8]) -> Result<(), String> {
    if ctx.len() > 255 {
        return Err("context too long".to_string());
    }
    if pk.len() != ML_DSA_65_PK_LEN {
        return Err("bad public key length".to_string());
    }
    if sig.len() != ML_DSA_65_SIG_LEN {
        return Err("bad signature length".to_string());
    }
    let enc = EncodedVerifyingKey::<MlDsa65>::try_from(pk)
        .map_err(|_| "bad public key length".to_string())?;
    let vk = VerifyingKey::<MlDsa65>::decode(&enc);
    let parsed =
        Signature::<MlDsa65>::try_from(sig).map_err(|_| "invalid signature".to_string())?;
    if !vk.verify_with_context(msg, ctx, &parsed) {
        return Err("invalid signature".to_string());
    }
    let lpk: [u8; ML_DSA_65_PK_LEN] = pk
        .try_into()
        .map_err(|_| "bad public key length".to_string())?;
    let lsig: [u8; ML_DSA_65_SIG_LEN] = sig
        .try_into()
        .map_err(|_| "invalid signature".to_string())?;
    libcrux_ml_dsa::ml_dsa_65::verify(
        &libcrux_ml_dsa::ml_dsa_65::MLDSA65VerificationKey::new(lpk),
        msg,
        ctx,
        &libcrux_ml_dsa::ml_dsa_65::MLDSA65Signature::new(lsig),
    )
    .map_err(|_| "invalid signature".to_string())
}

/// Verify that `pk` hashes to `creator_hex` and that `sig` is a wallet-context signature of `msg`.
pub fn verify_creator_wallet_signature(
    creator_hex: &str,
    pk_hex: &str,
    msg: &[u8],
    sig_hex: &str,
) -> Result<(), String> {
    let pk = decode_hex_exact(pk_hex, ML_DSA_65_PK_LEN, "public key")?;
    let sig = decode_hex_exact(sig_hex, ML_DSA_65_SIG_LEN, "signature")?;
    let derived = address_from_ml_dsa_pk(&pk)?;
    let derived_hex = hex::encode(derived);
    if !derived_hex.eq_ignore_ascii_case(creator_hex.trim()) {
        return Err("public key does not match the collection creator".to_string());
    }
    verify_ml_dsa_65(&pk, msg, WALLET_MESSAGE_CONTEXT, &sig)
}

fn decode_hex_exact(raw: &str, expect: usize, label: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    let bytes = hex::decode(trimmed).map_err(|_| format!("invalid {label} hex"))?;
    if bytes.len() != expect {
        return Err(format!("bad {label} length"));
    }
    Ok(bytes)
}

#[cfg(test)]
pub mod test_keys {
    use super::*;
    use ml_dsa::{B32, Keypair, SigningKey};

    pub struct TestKeypair {
        sk: SigningKey<MlDsa65>,
    }

    impl TestKeypair {
        pub fn from_seed(seed: [u8; 32]) -> Self {
            Self {
                sk: SigningKey::<MlDsa65>::from_seed(&B32::from(seed)),
            }
        }

        pub fn public_key(&self) -> Vec<u8> {
            self.sk.verifying_key().encode().as_slice().to_vec()
        }

        pub fn address_hex(&self) -> String {
            hex::encode(address_from_ml_dsa_pk(&self.public_key()).unwrap_or([0u8; 32]))
        }

        pub fn sign_wallet_message(&self, msg: &[u8]) -> Vec<u8> {
            self.sk
                .expanded_key()
                .sign_deterministic(msg, WALLET_MESSAGE_CONTEXT)
                .map(|s| s.encode().as_slice().to_vec())
                .unwrap_or_default()
        }

        pub fn sign_with_context(&self, msg: &[u8], ctx: &[u8]) -> Vec<u8> {
            self.sk
                .expanded_key()
                .sign_deterministic(msg, ctx)
                .map(|s| s.encode().as_slice().to_vec())
                .unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_keys::TestKeypair;
    use super::*;

    #[test]
    fn wallet_signature_round_trip_and_address_binding() {
        let kp = TestKeypair::from_seed([7u8; 32]);
        let pk = kp.public_key();
        assert_eq!(pk.len(), ML_DSA_65_PK_LEN);
        let msg = b"Blazar Bazaar collection profile";
        let sig = kp.sign_wallet_message(msg);
        assert_eq!(sig.len(), ML_DSA_65_SIG_LEN);
        verify_ml_dsa_65(&pk, msg, WALLET_MESSAGE_CONTEXT, &sig).expect("valid signature");
        verify_creator_wallet_signature(
            &kp.address_hex(),
            &hex::encode(&pk),
            msg,
            &hex::encode(&sig),
        )
        .expect("creator binding");
    }

    #[test]
    fn rejects_wrong_context_wrong_key_and_tampering() {
        let kp = TestKeypair::from_seed([7u8; 32]);
        let other = TestKeypair::from_seed([9u8; 32]);
        let msg = b"claim";
        let sig = kp.sign_wallet_message(msg);
        assert!(verify_ml_dsa_65(&kp.public_key(), msg, b"BBC/v1/tx", &sig).is_err());
        assert!(
            verify_creator_wallet_signature(
                &other.address_hex(),
                &hex::encode(kp.public_key()),
                msg,
                &hex::encode(&sig),
            )
            .is_err()
        );
        let mut bad = sig.clone();
        if let Some(b) = bad.get_mut(12) {
            *b ^= 1;
        }
        assert!(verify_ml_dsa_65(&kp.public_key(), msg, WALLET_MESSAGE_CONTEXT, &bad).is_err());
        let tx_sig = kp.sign_with_context(msg, b"BBC/v1/tx");
        assert!(verify_ml_dsa_65(&kp.public_key(), msg, WALLET_MESSAGE_CONTEXT, &tx_sig).is_err());
    }
}
