//! Encrypts everything Shade saves. The key lives in the Mac's Keychain, never next to the data.
use aes_gcm::{Aes256Gcm, KeyInit, aead::{Aead, Payload}};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    getrandom::fill(&mut out).expect("the system gives random numbers");
    out
}

pub fn lock(key: &[u8; 32], nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    Aes256Gcm::new(key.into()).encrypt(nonce.into(), Payload::from(data)).expect("memory to encrypt in")
}

pub fn unlock(key: &[u8; 32], nonce: &[u8; 12], data: &[u8]) -> Res<Vec<u8>> {
    Aes256Gcm::new(key.into()).decrypt(nonce.into(), Payload::from(data)).map_err(|_| "Could not decrypt".into())
}

#[derive(Clone)]
pub struct Vault([u8; 32]);

impl Vault {
    pub fn with_key(key: [u8; 32]) -> Self { Self(key) }

    /// The key from the Keychain. A new one is only made when there really is none: any other
    /// problem is an error, because a second key would make everything saved so far unreadable.
    #[cfg(target_os = "macos")]
    pub fn from_keychain(fresh: bool) -> Res<Self> {
        use security_framework::passwords::{get_generic_password, set_generic_password};
        const SERVICE: &str = "Shade";
        const ACCOUNT: &str = "Storage key";
        const NOT_FOUND: i32 = -25300;
        match get_generic_password(SERVICE, ACCOUNT) {
            Ok(key) => Ok(Self(key.try_into().map_err(|_| "The key in the Keychain is damaged")?)),
            Err(e) if e.code() == NOT_FOUND && fresh => {
                let key = random();
                set_generic_password(SERVICE, ACCOUNT, &key)?;
                Ok(Self(key))
            }
            Err(e) if e.code() == NOT_FOUND => Err("Shade’s key is missing from the Keychain".into()),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(target_os = "macos"))]
    pub fn from_keychain(_: bool) -> Res<Self> { Err("Shade can only keep its key safe on a Mac for now".into()) }

    pub fn seal(&self, data: &[u8]) -> Vec<u8> {
        let nonce = random();
        [nonce.as_slice(), &lock(&self.0, &nonce, data)].concat()
    }
    pub fn open(&self, data: &[u8]) -> Res<Vec<u8>> {
        let (nonce, rest) = data.split_first_chunk::<12>().ok_or("Too short")?;
        unlock(&self.0, nonce, rest)
    }
    pub fn text(&self, data: &[u8]) -> Res<String> { Ok(String::from_utf8(self.open(data)?)?) }
}
