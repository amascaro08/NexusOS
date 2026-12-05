// NexusOS — GPL-3.0-only.
// Pairing protocol derived from Moonlight Qt nvpairingmanager.cpp, commit
// 141ac1a289c8d42d009eac23a48ae877c3d3ed34, Moonlight contributors; Rust
// implementation copyright NexusOS contributors. See THIRD_PARTY_NOTICES.md.
//! Sunshine generation-7 pairing primitives, informed by the audited Moonlight Qt
//! transcript. No Debug/Serialize implementation for keys, PINs or transcripts.
use openssl::{
    asn1::Asn1Time,
    bn::{BigNum, MsbOption},
    hash::MessageDigest,
    pkey::{PKey, Private},
    rsa::Rsa,
    sign::{Signer, Verifier},
    symm::{Cipher, Crypter, Mode},
    x509::{X509, X509NameBuilder},
};

pub struct Identity {
    pub(crate) key: PKey<Private>,
    pub(crate) certificate: X509,
    pub(crate) client_id: String,
}
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("PC pairing cryptography failed")]
    Crypto,
    #[error("PC pairing data is malformed or unsupported")]
    Invalid,
    #[error("PC pairing challenge or certificate proof did not match")]
    Authentication,
}
pub type Result<T> = std::result::Result<T, Error>;
fn crypto<T>(result: std::result::Result<T, openssl::error::ErrorStack>) -> Result<T> {
    result.map_err(|_| Error::Crypto)
}
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    crypto(openssl::rand::rand_bytes(&mut bytes))?;
    Ok(bytes)
}
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 15) as usize] as char);
    }
    text
}
pub fn unhex(text: &str, maximum: usize) -> Result<Vec<u8>> {
    if text.len() > maximum.saturating_mul(2) || !text.len().is_multiple_of(2) {
        return Err(Error::Invalid);
    }
    let nibble = |v: u8| match v {
        b'0'..=b'9' => Ok(v - b'0'),
        b'a'..=b'f' => Ok(v - b'a' + 10),
        b'A'..=b'F' => Ok(v - b'A' + 10),
        _ => Err(Error::Invalid),
    };
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Ok((nibble(pair[0])? << 4) | nibble(pair[1])?))
        .collect()
}
pub fn new_pin() -> Result<String> {
    for _ in 0..16 {
        let value = u16::from_be_bytes(random()?);
        if value < 60_000 {
            return Ok(format!("{:04}", value % 10_000));
        }
    }
    Err(Error::Crypto)
}
impl Identity {
    pub fn generate() -> Result<Self> {
        let key = crypto(PKey::from_rsa(crypto(Rsa::generate(2048))?))?;
        let mut cert = crypto(X509::builder())?;
        crypto(cert.set_version(2))?;
        let mut serial = crypto(BigNum::new())?;
        crypto(serial.rand(128, MsbOption::ONE, false))?;
        let serial = crypto(serial.to_asn1_integer())?;
        crypto(cert.set_serial_number(&serial))?;
        let mut name = crypto(X509NameBuilder::new())?;
        crypto(name.append_entry_by_text("CN", "NexusOS client"))?;
        let name = name.build();
        crypto(cert.set_subject_name(&name))?;
        crypto(cert.set_issuer_name(&name))?;
        crypto(cert.set_pubkey(&key))?;
        let before = crypto(Asn1Time::days_from_now(0))?;
        let after = crypto(Asn1Time::days_from_now(3650))?;
        crypto(cert.set_not_before(&before))?;
        crypto(cert.set_not_after(&after))?;
        crypto(cert.sign(&key, MessageDigest::sha256()))?;
        Ok(Self {
            key,
            certificate: cert.build(),
            client_id: hex(&random::<8>()?),
        })
    }
    pub fn certificate_pem(&self) -> Result<Vec<u8>> {
        crypto(self.certificate.to_pem())
    }
    pub fn client_id(&self) -> &str {
        &self.client_id
    }
    fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut signer = crypto(Signer::new(MessageDigest::sha256(), &self.key))?;
        crypto(signer.update(bytes))?;
        crypto(signer.sign_to_vec())
    }
}
/// Input IV must match the host's key-ID-derived IV: first four random bytes,
/// followed by zeros. Randomising all sixteen bytes breaks input decryption.
pub fn input_credentials() -> Result<([u8; 16], [u8; 16])> {
    let mut iv = [0; 16];
    iv[..4].copy_from_slice(&random::<4>()?);
    Ok((random()?, iv))
}
fn cipher(bytes: &[u8], key: &[u8; 16], encrypt: bool) -> Result<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > 4096 || !bytes.len().is_multiple_of(16) {
        return Err(Error::Invalid);
    }
    let mut cipher = crypto(Crypter::new(
        Cipher::aes_128_ecb(),
        if encrypt {
            Mode::Encrypt
        } else {
            Mode::Decrypt
        },
        key,
        None,
    ))?;
    cipher.pad(false);
    let mut output = vec![0; bytes.len() + 16];
    let used = crypto(cipher.update(bytes, &mut output))?;
    let tail = crypto(cipher.finalize(&mut output[used..]))?;
    output.truncate(used + tail);
    Ok(output)
}
fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut sha = openssl::sha::Sha256::new();
    for part in parts {
        sha.update(part);
    }
    sha.finish()
}
pub struct Pairing {
    key: [u8; 16],
    challenge: [u8; 16],
    secret: [u8; 16],
    expected: Option<[u8; 32]>,
    server: X509,
}
impl Pairing {
    pub fn new(pin: &str, salt: [u8; 16], server_pem: &[u8]) -> Result<Self> {
        if pin.len() != 4 || !pin.bytes().all(|v| v.is_ascii_digit()) || server_pem.len() > 16384 {
            return Err(Error::Invalid);
        }
        let server = crypto(X509::from_pem(server_pem))?;
        let hash = digest(&[&salt, pin.as_bytes()]);
        let mut key = [0; 16];
        key.copy_from_slice(&hash[..16]);
        Ok(Self {
            key,
            challenge: random()?,
            secret: random()?,
            expected: None,
            server,
        })
    }
    pub fn encrypted_challenge(&self) -> Result<Vec<u8>> {
        cipher(&self.challenge, &self.key, true)
    }
    pub fn answer(&mut self, identity: &Identity, encrypted: &[u8]) -> Result<Vec<u8>> {
        if self.expected.is_some() {
            return Err(Error::Invalid);
        }
        let decoded = cipher(encrypted, &self.key, false)?;
        if decoded.len() != 48 {
            return Err(Error::Invalid);
        }
        let mut expected = [0; 32];
        expected.copy_from_slice(&decoded[..32]);
        self.expected = Some(expected);
        let response = digest(&[
            &decoded[32..48],
            identity.certificate.signature().as_slice(),
            &self.secret,
        ]);
        cipher(&response, &self.key, true)
    }
    /// Consumes the transcript. The server certificate is trusted only after both
    /// its signature proof and PIN-derived challenge comparison succeed.
    pub fn finish(self, identity: &Identity, server_secret: &[u8]) -> Result<Vec<u8>> {
        let expected = self.expected.ok_or(Error::Invalid)?;
        if server_secret.len() <= 16 || server_secret.len() > 16384 {
            return Err(Error::Invalid);
        }
        let secret = &server_secret[..16];
        let public = crypto(self.server.public_key())?;
        let mut verifier = crypto(Verifier::new(MessageDigest::sha256(), &public))?;
        crypto(verifier.update(secret))?;
        if !crypto(verifier.verify(&server_secret[16..]))? {
            return Err(Error::Authentication);
        }
        let actual = digest(&[&self.challenge, self.server.signature().as_slice(), secret]);
        if !openssl::memcmp::eq(&actual, &expected) {
            return Err(Error::Authentication);
        }
        let mut response = self.secret.to_vec();
        response.extend(identity.sign(&self.secret)?);
        Ok(response)
    }
}
impl Drop for Pairing {
    fn drop(&mut self) {
        self.key.fill(0);
        self.secret.fill(0);
        self.challenge.fill(0);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transcript_authenticates_both_challenges_and_certificate_signatures() {
        let client = Identity::generate().unwrap();
        let server = Identity::generate().unwrap();
        let salt = [1; 16];
        let mut pairing = Pairing::new("1234", salt, &server.certificate_pem().unwrap()).unwrap();
        let hash = digest(&[&salt, b"1234"]);
        let mut key = [0; 16];
        key.copy_from_slice(&hash[..16]);
        let challenge = cipher(&pairing.encrypted_challenge().unwrap(), &key, false).unwrap();
        let server_secret = [3; 16];
        let server_challenge = [2; 16];
        let mut response = digest(&[
            &challenge,
            server.certificate.signature().as_slice(),
            &server_secret,
        ])
        .to_vec();
        response.extend(server_challenge);
        let answered = pairing
            .answer(&client, &cipher(&response, &key, true).unwrap())
            .unwrap();
        assert!(
            pairing
                .answer(&client, &cipher(&response, &key, true).unwrap())
                .is_err()
        );
        let mut proof = server_secret.to_vec();
        proof.extend(server.sign(&server_secret).unwrap());
        let client_proof = pairing.finish(&client, &proof).unwrap();
        let secret = &client_proof[..16];
        assert_eq!(
            cipher(&answered, &key, false).unwrap(),
            digest(&[
                &server_challenge,
                client.certificate.signature().as_slice(),
                secret
            ])
        );
        let public = client.certificate.public_key().unwrap();
        let mut verifier = Verifier::new(MessageDigest::sha256(), &public).unwrap();
        verifier.update(secret).unwrap();
        assert!(verifier.verify(&client_proof[16..]).unwrap());
    }
    #[test]
    fn bad_signature_wrong_challenge_and_out_of_order_proofs_never_complete() {
        let client = Identity::generate().unwrap();
        let server = Identity::generate().unwrap();
        let pem = server.certificate_pem().unwrap();
        assert!(
            Pairing::new("1234", [1; 16], &pem)
                .unwrap()
                .finish(&client, &[0; 32])
                .is_err()
        );
        let secret = [3; 16];
        let mut proof = secret.to_vec();
        proof.extend(server.sign(&secret).unwrap());
        for bad_signature in [false, true] {
            let mut pairing = Pairing::new("1234", [1; 16], &pem).unwrap();
            let response = cipher(&[0; 48], &pairing.key, true).unwrap();
            pairing.answer(&client, &response).unwrap();
            let mut trial = proof.clone();
            if bad_signature {
                trial[20] ^= 1;
            }
            assert!(matches!(
                pairing.finish(&client, &trial),
                Err(Error::Authentication)
            ));
        }
    }
    #[test]
    fn bounded_hex_cipher_and_input_iv_reject_malformed_data() {
        assert_eq!(unhex("00aAFF", 3).unwrap(), vec![0, 170, 255]);
        for value in ["0", "xx", "01020304"] {
            assert!(unhex(value, 3).is_err());
        }
        assert!(cipher(&[1; 17], &[0; 16], true).is_err());
        assert!(cipher(&vec![0; 4112], &[0; 16], false).is_err());
        let (_, iv) = input_credentials().unwrap();
        assert_eq!(&iv[4..], &[0; 12]);
        let pin = new_pin().unwrap();
        assert_eq!(pin.len(), 4);
        assert!(pin.bytes().all(|v| v.is_ascii_digit()));
    }
}
