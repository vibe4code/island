//! UKEY2 (server side) and SecureMessage for Quick Share, pure Rust
//! (p256 + RustCrypto, no OpenSSL). Derivation as in Google's ukey2 and
//! Chromium's d2d_crypto_ops: ECDH P-256 → SHA-256 → HKDF "UKEY2 v1 auth"/
//! "UKEY2 v1 next" → D2D client/server keys → AES-256-CBC + HMAC-SHA256.

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
use p256::{EncodedPoint, PublicKey, SecretKey};
use prost::Message;
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256, Sha512};

use super::proto::*;

type HmacSha256 = Hmac<Sha256>;
type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

pub fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    b
}

fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, &mut out)
        .expect("32 bytes is a valid HKDF length");
    out
}

/// Unsigned big-endian → minimal two's-complement big-endian (Java BigInteger).
pub fn signed_be(unsigned: &[u8]) -> Vec<u8> {
    let start = unsigned
        .iter()
        .position(|&b| b != 0)
        .unwrap_or(unsigned.len());
    let mut v = unsigned[start..].to_vec();
    if v.first().is_none_or(|&b| b & 0x80 != 0) {
        v.insert(0, 0);
    }
    v
}

/// Two's-complement coordinate (maybe 33 bytes with a leading 0, maybe
/// shorter) → exactly 32 bytes.
fn coord32(v: &[u8]) -> Option<[u8; 32]> {
    let v = if v.len() > 32 {
        let (head, tail) = v.split_at(v.len() - 32);
        if head.iter().any(|&b| b != 0) {
            return None;
        }
        tail
    } else {
        v
    };
    let mut out = [0u8; 32];
    out[32 - v.len()..].copy_from_slice(v);
    Some(out)
}

pub fn generic_public_key(pk: &PublicKey) -> GenericPublicKey {
    let p = pk.to_encoded_point(false);
    GenericPublicKey {
        r#type: EC_P256,
        ec_p256_public_key: Some(EcP256PublicKey {
            x: signed_be(p.x().expect("uncompressed")),
            y: signed_be(p.y().expect("uncompressed")),
        }),
    }
}

pub fn parse_public_key(raw: &[u8]) -> Result<PublicKey, String> {
    let g = GenericPublicKey::decode(raw).map_err(|e| e.to_string())?;
    let k = g
        .ec_p256_public_key
        .ok_or(crate::i18n::tr("kein P-256-Schlüssel", "no P-256 key"))?;
    let (x, y) = (
        coord32(&k.x).ok_or(crate::i18n::tr("x zu lang", "x too long"))?,
        coord32(&k.y).ok_or(crate::i18n::tr("y zu lang", "y too long"))?,
    );
    let point = EncodedPoint::from_affine_coordinates(&x.into(), &y.into(), false);
    Option::from(PublicKey::from_encoded_point(&point))
        .ok_or_else(|| crate::i18n::tr("ungültiger Punkt", "invalid point").into())
}

/// Nearby Share's 4-digit PIN from the UKEY2 auth string (Chromium
/// nearby_sharing_service_impl: signed bytes, base 31, mod 9973).
pub fn pin(auth: &[u8]) -> String {
    let (mut hash, mut mult) = (0i32, 1i32);
    for &b in auth {
        hash = (hash + (b as i8) as i32 * mult) % 9973;
        mult = (mult * 31) % 9973;
    }
    format!("{:04}", hash.abs())
}

/// Keys after the handshake, from the server's point of view.
#[derive(Clone)]
pub struct Keys {
    pub decrypt: [u8; 32],
    pub recv_hmac: [u8; 32],
    pub encrypt: [u8; 32],
    pub send_hmac: [u8; 32],
    pub pin: String,
}

/// Derive everything from the shared ECDH secret and the two raw init messages.
pub fn derive(shared_x: &[u8], client_init: &[u8], server_init: &[u8]) -> Keys {
    let derived = Sha256::digest(shared_x);
    let info = [client_init, server_init].concat();
    let auth = hkdf(b"UKEY2 v1 auth", &derived, &info);
    let next = hkdf(b"UKEY2 v1 next", &derived, &info);
    let d2d_salt = Sha256::digest(b"D2D");
    let d2d_client = hkdf(&d2d_salt, &next, b"client");
    let d2d_server = hkdf(&d2d_salt, &next, b"server");
    let sm_salt = Sha256::digest(b"SecureMessage");
    Keys {
        decrypt: hkdf(&sm_salt, &d2d_client, b"ENC:2"),
        recv_hmac: hkdf(&sm_salt, &d2d_client, b"SIG:1"),
        encrypt: hkdf(&sm_salt, &d2d_server, b"ENC:2"),
        send_hmac: hkdf(&sm_salt, &d2d_server, b"SIG:1"),
        pin: pin(&auth),
    }
}

/// Server half of UKEY2.
pub struct Ukey2Server {
    secret: SecretKey,
    client_init: Vec<u8>,
    server_init: Vec<u8>,
    commitment: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Ukey2Error {
    /// Send this alert type, then close.
    Alert(i32, &'static str),
    Fatal(String),
}

impl Ukey2Server {
    /// Handle ClientInit (raw message bytes) → (state, ServerInit bytes to send).
    pub fn new(client_init_raw: &[u8]) -> Result<(Self, Vec<u8>), Ukey2Error> {
        use Ukey2Error::Alert;
        let msg = Ukey2Message::decode(client_init_raw).map_err(|_| Alert(1, "BAD_MESSAGE"))?;
        if msg.message_type != Some(ukey_type::CLIENT_INIT) {
            return Err(Alert(2, "BAD_MESSAGE_TYPE"));
        }
        let init = Ukey2ClientInit::decode(msg.message_data.as_deref().unwrap_or_default())
            .map_err(|_| Alert(4, "BAD_MESSAGE_DATA"))?;
        if init.version != Some(1) {
            return Err(Alert(100, "BAD_VERSION"));
        }
        if init.random.as_ref().map(Vec::len) != Some(32) {
            return Err(Alert(101, "BAD_RANDOM"));
        }
        let commitment = init
            .cipher_commitments
            .iter()
            .find(|c| c.handshake_cipher == Some(P256_SHA512))
            .and_then(|c| c.commitment.clone())
            .ok_or(Alert(102, "BAD_HANDSHAKE_CIPHER"))?;
        if init.next_protocol.as_deref() != Some("AES_256_CBC-HMAC_SHA256") {
            return Err(Alert(103, "BAD_NEXT_PROTOCOL"));
        }
        let secret = SecretKey::random(&mut OsRng);
        let server_init = Ukey2Message {
            message_type: Some(ukey_type::SERVER_INIT),
            message_data: Some(
                Ukey2ServerInit {
                    version: Some(1),
                    random: Some(random(32)),
                    handshake_cipher: Some(P256_SHA512),
                    public_key: Some(generic_public_key(&secret.public_key()).encode_to_vec()),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();
        Ok((
            Self {
                secret,
                client_init: client_init_raw.to_vec(),
                server_init: server_init.clone(),
                commitment,
            },
            server_init,
        ))
    }

    /// Handle ClientFinished (raw message bytes) → session keys.
    pub fn finish(self, client_finish_raw: &[u8]) -> Result<Keys, Ukey2Error> {
        if Sha512::digest(client_finish_raw).as_slice() != self.commitment.as_slice() {
            return Err(Ukey2Error::Fatal(
                crate::i18n::tr("Commitment passt nicht", "Commitment doesn't match").into(),
            ));
        }
        let msg = Ukey2Message::decode(client_finish_raw)
            .map_err(|_| Ukey2Error::Alert(1, "BAD_MESSAGE"))?;
        if msg.message_type != Some(ukey_type::CLIENT_FINISH) {
            return Err(Ukey2Error::Alert(2, "BAD_MESSAGE_TYPE"));
        }
        let fin = Ukey2ClientFinished::decode(msg.message_data.as_deref().unwrap_or_default())
            .map_err(|_| Ukey2Error::Alert(4, "BAD_MESSAGE_DATA"))?;
        let peer = parse_public_key(fin.public_key.as_deref().unwrap_or_default())
            .map_err(|_| Ukey2Error::Alert(104, "BAD_PUBLIC_KEY"))?;
        let shared = p256::ecdh::diffie_hellman(self.secret.to_nonzero_scalar(), peer.as_affine());
        Ok(derive(
            shared.raw_secret_bytes(),
            &self.client_init,
            &self.server_init,
        ))
    }
}

pub fn alert(kind: i32) -> Vec<u8> {
    Ukey2Message {
        message_type: Some(ukey_type::ALERT),
        message_data: Some(
            Ukey2Alert {
                r#type: Some(kind),
                error_message: None,
            }
            .encode_to_vec(),
        ),
    }
    .encode_to_vec()
}

// ---- SecureMessage -----------------------------------------------------------

/// Encrypt one D2D message (sequence number + payload) as a SecureMessage.
pub fn seal(enc_key: &[u8; 32], hmac_key: &[u8; 32], seq: i32, payload: &[u8]) -> Vec<u8> {
    let d2d = DeviceToDeviceMessage {
        message: Some(payload.to_vec()),
        sequence_number: Some(seq),
    }
    .encode_to_vec();
    let iv: [u8; 16] = random(16).try_into().expect("16 bytes");
    let body = Aes256CbcEnc::new(enc_key.into(), &iv.into()).encrypt_padded_vec_mut::<Pkcs7>(&d2d);
    let hb = HeaderAndBody {
        header: Header {
            signature_scheme: HMAC_SHA256,
            encryption_scheme: AES_256_CBC,
            iv: Some(iv.to_vec()),
            public_metadata: Some(
                GcmMetadata {
                    r#type: 13,
                    version: Some(1),
                }
                .encode_to_vec(),
            ),
        },
        body,
    }
    .encode_to_vec();
    let mut mac = HmacSha256::new_from_slice(hmac_key).expect("any key size");
    mac.update(&hb);
    SecureMessage {
        header_and_body: hb,
        signature: mac.finalize().into_bytes().to_vec(),
    }
    .encode_to_vec()
}

/// Verify + decrypt a SecureMessage → (sequence number, payload).
pub fn open(dec_key: &[u8; 32], hmac_key: &[u8; 32], raw: &[u8]) -> Result<(i32, Vec<u8>), String> {
    let sm = SecureMessage::decode(raw).map_err(|e| e.to_string())?;
    let mut mac = HmacSha256::new_from_slice(hmac_key).expect("any key size");
    mac.update(&sm.header_and_body);
    mac.verify_slice(&sm.signature)
        .map_err(|_| crate::i18n::tr("Signatur falsch", "Wrong signature"))?;
    let hb = HeaderAndBody::decode(sm.header_and_body.as_slice()).map_err(|e| e.to_string())?;
    let iv: [u8; 16] = hb
        .header
        .iv
        .as_deref()
        .and_then(|v| v.try_into().ok())
        .ok_or(crate::i18n::tr("IV fehlt", "IV missing"))?;
    let plain = Aes256CbcDec::new(dec_key.into(), &iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(&hb.body)
        .map_err(|_| crate::i18n::tr("Entschlüsseln fehlgeschlagen", "Decryption failed"))?;
    let d2d = DeviceToDeviceMessage::decode(plain.as_slice()).map_err(|e| e.to_string())?;
    Ok((
        d2d.sequence_number.unwrap_or(0),
        d2d.message.unwrap_or_default(),
    ))
}

// ---- Advertising -------------------------------------------------------------

/// mDNS instance name: 0x23, 4-byte endpoint id, service id FC 9F 5E, 0 0.
pub fn mdns_name(endpoint_id: &[u8; 4]) -> String {
    let mut b = vec![0x23];
    b.extend_from_slice(endpoint_id);
    b.extend_from_slice(&[0xFC, 0x9F, 0x5E, 0, 0]);
    URL_SAFE_NO_PAD.encode(b)
}

/// Endpoint info: flags (visible, device type 3 = laptop), 16 random bytes,
/// name with a 1-byte length.
pub fn endpoint_info(name: &str) -> Vec<u8> {
    let mut b = vec![3 << 1];
    b.extend(random(16));
    let mut n = name.as_bytes().to_vec();
    // Cut on a char boundary at ≤ 64 bytes.
    if n.len() > 64 {
        let mut end = 64;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        n.truncate(end);
    }
    b.push(n.len() as u8);
    b.extend(n);
    b
}

/// Sender's name and device type ("Pixel 9", 1 = phone) from its endpoint info.
pub fn parse_endpoint_info(info: &[u8]) -> Option<(String, u8)> {
    let len = *info.get(17)? as usize;
    let name = info.get(18..18 + len)?;
    Some((
        String::from_utf8_lossy(name).into_owned(),
        (info[0] >> 1) & 7,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal UKEY2 client, to run the whole handshake against our server.
    fn client_handshake() -> (Keys, Keys) {
        let csecret = SecretKey::random(&mut OsRng);
        let finish = Ukey2Message {
            message_type: Some(ukey_type::CLIENT_FINISH),
            message_data: Some(
                Ukey2ClientFinished {
                    public_key: Some(generic_public_key(&csecret.public_key()).encode_to_vec()),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();
        let init = Ukey2Message {
            message_type: Some(ukey_type::CLIENT_INIT),
            message_data: Some(
                Ukey2ClientInit {
                    version: Some(1),
                    random: Some(random(32)),
                    cipher_commitments: vec![CipherCommitment {
                        handshake_cipher: Some(P256_SHA512),
                        commitment: Some(Sha512::digest(&finish).to_vec()),
                    }],
                    next_protocol: Some("AES_256_CBC-HMAC_SHA256".into()),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();

        let (server, server_init) = Ukey2Server::new(&init).unwrap();
        let skeys = server.finish(&finish).unwrap();

        // Client side derivation from the server's public key.
        let msg = Ukey2Message::decode(server_init.as_slice()).unwrap();
        let si = Ukey2ServerInit::decode(msg.message_data.unwrap().as_slice()).unwrap();
        let spk = parse_public_key(&si.public_key.unwrap()).unwrap();
        let shared = p256::ecdh::diffie_hellman(csecret.to_nonzero_scalar(), spk.as_affine());
        let ckeys = derive(shared.raw_secret_bytes(), &init, &server_init);
        (skeys, ckeys)
    }

    #[test]
    fn handshake_and_secure_messages() {
        let (s, c) = client_handshake();
        assert_eq!(s.pin, c.pin);
        assert_eq!(s.pin.len(), 4);
        // Client → server: client encrypts with its "server-POV decrypt" key.
        let sealed = seal(&c.decrypt, &c.recv_hmac, 1, b"hallo");
        assert_eq!(
            open(&s.decrypt, &s.recv_hmac, &sealed).unwrap(),
            (1, b"hallo".to_vec())
        );
        // Server → client.
        let sealed = seal(&s.encrypt, &s.send_hmac, 7, &[0u8; 100]);
        assert_eq!(
            open(&c.encrypt, &c.send_hmac, &sealed).unwrap(),
            (7, vec![0u8; 100])
        );
        // Tampering is caught.
        let mut bad = seal(&s.encrypt, &s.send_hmac, 1, b"x");
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(open(&c.encrypt, &c.send_hmac, &bad).is_err());
    }

    #[test]
    fn wrong_commitment_is_rejected() {
        let init = Ukey2Message {
            message_type: Some(ukey_type::CLIENT_INIT),
            message_data: Some(
                Ukey2ClientInit {
                    version: Some(1),
                    random: Some(random(32)),
                    cipher_commitments: vec![CipherCommitment {
                        handshake_cipher: Some(P256_SHA512),
                        commitment: Some(vec![0; 64]),
                    }],
                    next_protocol: Some("AES_256_CBC-HMAC_SHA256".into()),
                }
                .encode_to_vec(),
            ),
        }
        .encode_to_vec();
        let (server, _) = Ukey2Server::new(&init).unwrap();
        assert!(matches!(server.finish(b"x"), Err(Ukey2Error::Fatal(_))));
        // Unsupported next protocol → alert 103.
        let mut bad = Ukey2ClientInit::decode(
            Ukey2Message::decode(init.as_slice())
                .unwrap()
                .message_data
                .unwrap()
                .as_slice(),
        )
        .unwrap();
        bad.next_protocol = Some("x".into());
        let raw = Ukey2Message {
            message_type: Some(ukey_type::CLIENT_INIT),
            message_data: Some(bad.encode_to_vec()),
        }
        .encode_to_vec();
        assert_eq!(
            Ukey2Server::new(&raw).err(),
            Some(Ukey2Error::Alert(103, "BAD_NEXT_PROTOCOL"))
        );
    }

    #[test]
    fn integers_and_coordinates() {
        assert_eq!(signed_be(&[0x00, 0x7F]), vec![0x7F]);
        assert_eq!(signed_be(&[0x80, 0x01]), vec![0x00, 0x80, 0x01]);
        assert_eq!(signed_be(&[0, 0]), vec![0]);
        let mut x = [0u8; 32];
        x[31] = 5;
        assert_eq!(coord32(&signed_be(&x)).unwrap(), x);
        let mut y = [0xFFu8; 32];
        y[0] = 0x80;
        assert_eq!(coord32(&signed_be(&y)).unwrap(), y);
        assert!(coord32(&[1; 33]).is_none());
    }

    #[test]
    fn pin_matches_chromium() {
        // Hand-computed: bytes [1, 2] → 1*1 + 2*31 = 63; [0xFF] → -1 → "0001".
        assert_eq!(pin(&[1, 2]), "0063");
        assert_eq!(pin(&[0xFF]), "0001");
    }

    #[test]
    fn advertising_records() {
        let name = mdns_name(b"AbCd");
        assert_eq!(
            URL_SAFE_NO_PAD.decode(&name).unwrap(),
            [0x23, b'A', b'b', b'C', b'd', 0xFC, 0x9F, 0x5E, 0, 0]
        );
        let info = endpoint_info("Mein PC");
        assert_eq!(parse_endpoint_info(&info), Some(("Mein PC".into(), 3)));
        let long = "ä".repeat(40); // 80 bytes → cut to 64 on a boundary
        let (n, _) = parse_endpoint_info(&endpoint_info(&long)).unwrap();
        assert_eq!(n, "ä".repeat(32));
        assert!(parse_endpoint_info(&[0; 10]).is_none());
    }
}
