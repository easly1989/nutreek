//! Turns a row of the Go app's `passkeys` table into the credential of each Rust library.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use webauthn_rs_core::{
    error::WebauthnError,
    proto::{
        AttestationFormat, AttestationMetadata, COSEKey, Credential, ParsedAttestation,
        ParsedAttestationData, RegisteredExtensions, UserVerificationPolicy,
    },
};

/// The columns a sign-in needs. `credential` is the JSON of go-webauthn's `Credential`.
pub struct Row {
    pub user_handle: Vec<u8>,
    pub credential_id: Vec<u8>,
    pub credential: String,
    pub sign_count: u32,
}

impl Row {
    /// The COSE key as the authenticator sent it, and the flags BE and BS.
    fn parts(&self) -> (Vec<u8>, bool, bool) {
        let c: Value = serde_json::from_str(&self.credential).expect("credential is JSON");
        let flag = |name| c["flags"][name].as_bool().expect("flag");
        let key = c["publicKey"].as_str().expect("publicKey");
        (
            STANDARD.decode(key).expect("Go writes padded base64"),
            flag("backupEligible"),
            flag("backupState"),
        )
    }

    pub fn to_webauthn_rs(&self) -> Result<Credential, WebauthnError> {
        let (key, backup_eligible, backup_state) = self.parts();
        let key: serde_cbor_2::Value = serde_cbor_2::from_slice(&key).expect("the key is CBOR");
        Ok(Credential {
            cred_id: self.credential_id.clone(),
            cred: COSEKey::try_from(&key)?,
            counter: self.sign_count,
            transports: None,
            user_verified: true, // the Go app refuses a registration without it
            backup_eligible,
            backup_state,
            registration_policy: UserVerificationPolicy::Required,
            extensions: RegisteredExtensions::none(),
            attestation: ParsedAttestation {
                data: ParsedAttestationData::None,
                metadata: AttestationMetadata::None,
            },
            attestation_format: AttestationFormat::None,
        })
    }

    pub fn to_passkey_auth(&self) -> passkey_auth::PasskeyCredential {
        let (key, backup_eligible, backup_state) = self.parts();
        let mut c = passkey_auth::PasskeyCredential::new(
            passkey_auth::CredentialId(self.credential_id.clone()),
            passkey_auth::CosePublicKey(key),
            self.sign_count,
        );
        c.backup_eligible = Some(backup_eligible);
        c.backup_state = Some(backup_state);
        c
    }
}
