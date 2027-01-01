//! Encryption of coop connections.
//!
//! Both sides start with SPAKE2, which turns the password into a new random key for each
//! connection. The password itself is never sent, not even in a form that could be used to try out
//! passwords later: whoever pretends to be the other side can check one guess per connection.
//! Everything after that is encrypted with ChaCha20-Poly1305, which also notices when messages
//! were changed, repeated, left out or reordered.
//!
//! Without a password, listening is still impossible, but somebody who controls the connection
//! could pretend to be the other side.

use chacha20poly1305::{AeadInPlace, ChaCha20Poly1305, Key, KeyInit, Nonce, Tag};
use hkdf::Hkdf;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::io::{self, Read};

const TAG: usize = 16;
const LENGTH: usize = 4;

/// An exchange of keys that waits for the message of the other side
pub struct Exchange {
    state: Spake2<Ed25519Group>,
    is_server: bool,
}

impl Exchange {
    /// Also returns the message for the other side.
    pub fn start(password: &str, is_server: bool) -> (Self, Vec<u8>) {
        let start = match is_server {
            true => Spake2::start_b,
            false => Spake2::start_a,
        };
        let names = ["guest", "host"].map(|n| Identity::new(n.as_bytes()));
        let (state, message) = start(&Password::new(password), &names[0], &names[1]);
        (Self { state, is_server }, message)
    }

    /// With different passwords, this gives keys that do not fit together.
    pub fn finish(self, message: &[u8], protocol: u32) -> io::Result<(Sealer, Opener)> {
        let (sealer, opener, _) = self.finish_with_datagrams(message, protocol)?;
        Ok((sealer, opener))
    }

    /// The same with other keys for what is sent besides the connection
    pub fn finish_with_datagrams(
        self,
        message: &[u8],
        protocol: u32,
    ) -> io::Result<(Sealer, Opener, DatagramKeys)> {
        let invalid = |_| io::Error::new(io::ErrorKind::InvalidData, "key exchange failed");
        let secret = self.state.finish(message).map_err(invalid)?;
        let keys = Hkdf::<Sha256>::new(Some(b"DDNet Map Editor coop"), &secret);
        let expand = |purpose: u8, key: &mut [u8]| {
            let info = [&protocol.to_le_bytes()[..], &[purpose]];
            let result = keys.expand_multi_info(&info, key);
            result.expect("the length is allowed");
        };
        let cipher_for = |purpose: u8| {
            let mut key = Key::default();
            expand(purpose, &mut key);
            ChaCha20Poly1305::new(&key)
        };
        let cipher = |from_server: bool| cipher_for(from_server as u8);
        let mut id = [0; 8];
        expand(4, &mut id);
        let datagrams = DatagramKeys {
            id: u64::from_le_bytes(id),
            sealer: cipher_for(2 + self.is_server as u8),
            opener: cipher_for(2 + !self.is_server as u8),
            sent: 0,
            next: 0,
        };
        let sealer = Sealer {
            cipher: cipher(self.is_server),
            count: 0,
        };
        let opener = Opener {
            cipher: cipher(!self.is_server),
            count: 0,
        };
        Ok((sealer, opener, datagrams))
    }
}

/// What a datagram needs besides its content
pub const OVERHEAD: usize = COUNT + TAG;
const COUNT: usize = 8;

/// Encrypts datagrams in both directions. They can get lost, so each of them has its number.
pub struct DatagramKeys {
    /// The same on both sides
    pub id: u64,
    sealer: ChaCha20Poly1305,
    opener: ChaCha20Poly1305,
    sent: u64,
    /// The lowest number that is accepted
    next: u64,
}

impl DatagramKeys {
    /// Count (u64), encrypted content, tag.
    pub fn seal(&mut self, content: &[u8]) -> Vec<u8> {
        let mut datagram = self.sent.to_le_bytes().to_vec();
        datagram.extend(content);
        let nonce = nonce(&mut self.sent);
        let tag = self
            .sealer
            .encrypt_in_place_detached(&nonce, &[], &mut datagram[COUNT..])
            .expect("datagrams are small");
        datagram.extend(tag);
        datagram
    }

    /// Returns nothing for everything that is not from the other side, or not newer than the last
    /// one, so that nobody can repeat them.
    pub fn open(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        let (count, content) = datagram.split_first_chunk::<COUNT>()?;
        let (content, tag) = content.split_last_chunk::<TAG>()?;
        let mut count = u64::from_le_bytes(*count);
        if count < self.next || count == u64::MAX {
            return None;
        }
        let mut content = content.to_vec();
        self.opener
            .decrypt_in_place_detached(&nonce(&mut count), &[], &mut content, tag.into())
            .ok()?;
        self.next = count;
        Some(content)
    }
}

/// Each number is used once per key, as there is a new key for every connection and direction.
fn nonce(count: &mut u64) -> Nonce {
    let mut nonce = Nonce::default();
    nonce[..8].copy_from_slice(&count.to_le_bytes());
    *count = count.checked_add(1).expect("never that many messages");
    nonce
}

/// Encrypts the messages of one direction.
pub struct Sealer {
    cipher: ChaCha20Poly1305,
    count: u64,
}

impl Sealer {
    /// Frame: length (u32), encrypted content, tag.
    pub fn seal(&mut self, content: &[u8]) -> Vec<u8> {
        let length = ((content.len() + TAG) as u32).to_le_bytes();
        let mut frame = Vec::with_capacity(LENGTH + content.len() + TAG);
        frame.extend(length);
        frame.extend(content);
        let nonce = nonce(&mut self.count);
        let body = &mut frame[LENGTH..];
        let tag = self
            .cipher
            .encrypt_in_place_detached(&nonce, &length, body)
            .expect("messages are smaller than the limit of 256 GB");
        frame.extend(tag);
        frame
    }
}

/// Decrypts the messages of one direction.
pub struct Opener {
    cipher: ChaCha20Poly1305,
    count: u64,
}

impl Opener {
    /// Whether nothing was received that fits to the own password
    pub fn is_unproven(&self) -> bool {
        self.count == 0
    }

    /// Reads and decrypts one message. The error is of the kind `Other` if that is impossible.
    pub fn open(&mut self, stream: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
        let mut length = [0; LENGTH];
        stream.read_exact(&mut length)?;
        let size = u32::from_le_bytes(length) as usize;
        let mut content = read_exactly(stream, size, limit + TAG)?;
        let broken = || io::Error::other("a message could not be decrypted");
        let end = size.checked_sub(TAG).ok_or_else(broken)?;
        let tag = *Tag::from_slice(&content[end..]);
        content.truncate(end);
        let mut count = self.count;
        self.cipher
            .decrypt_in_place_detached(&nonce(&mut count), &length, &mut content, &tag)
            .map_err(|_| broken())?;
        self.count = count;
        Ok(content)
    }
}

/// Grows with the data that really arrives instead of trusting the announced length.
pub fn read_exactly(stream: &mut impl Read, size: usize, limit: usize) -> io::Result<Vec<u8>> {
    if size > limit {
        let text = "message is too large";
        return Err(io::Error::new(io::ErrorKind::InvalidData, text));
    }
    let mut content = vec![];
    stream.take(size as u64).read_to_end(&mut content)?;
    match content.len() == size {
        true => Ok(content),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(guest: &str, host: &str) -> [(Sealer, Opener); 2] {
        let (a, to_host) = Exchange::start(guest, false);
        let (b, to_guest) = Exchange::start(host, true);
        [
            a.finish(&to_guest, 1).unwrap(),
            b.finish(&to_host, 1).unwrap(),
        ]
    }

    fn open(opener: &mut Opener, frame: &[u8]) -> Option<Vec<u8>> {
        opener.open(&mut &frame[..], 1000).ok()
    }

    #[test]
    fn both_directions_work_with_the_same_password() {
        for password in ["", "secret", "pässwörd"] {
            let [(mut a, mut from_b), (mut b, mut from_a)] = connect(password, password);
            for text in [&b"hello"[..], b"", b"hello"] {
                assert_eq!(open(&mut from_a, &a.seal(text)).unwrap(), text);
                assert_eq!(open(&mut from_b, &b.seal(text)).unwrap(), text);
            }
        }
    }

    #[test]
    fn different_passwords_do_not_fit() {
        for (guest, host) in [("secret", "Secret"), ("", "secret"), ("secret", "")] {
            let [(mut a, mut from_b), (mut b, mut from_a)] = connect(guest, host);
            assert_eq!(open(&mut from_a, &a.seal(b"hello")), None);
            assert_eq!(open(&mut from_b, &b.seal(b"hello")), None);
            assert!(from_a.is_unproven() && from_b.is_unproven());
        }
    }

    #[test]
    fn every_change_is_noticed() {
        let [(mut a, mut from_b), (_, mut from_a)] = connect("secret", "secret");
        let first = a.seal(b"the first message");
        let second = a.seal(b"the second message");
        assert_ne!(a.seal(b"same"), a.seal(b"same"));
        for i in 0..first.len() {
            let mut changed = first.clone();
            changed[i] ^= 1;
            assert_eq!(open(&mut from_a, &changed), None, "byte {i}");
        }
        // Left out, sent back, and repeated
        assert_eq!(open(&mut from_a, &second), None);
        assert_eq!(open(&mut from_b, &first), None);
        assert!(open(&mut from_a, &first).is_some());
        assert_eq!(open(&mut from_a, &first), None);
        assert!(open(&mut from_a, &second).is_some());
    }

    #[test]
    fn datagrams_can_get_lost_but_not_be_repeated() {
        let (a, to_host) = Exchange::start("secret", false);
        let (b, to_guest) = Exchange::start("secret", true);
        let (mut stream, _, mut a) = a.finish_with_datagrams(&to_guest, 1).unwrap();
        let (_, _, mut b) = b.finish_with_datagrams(&to_host, 1).unwrap();
        assert_eq!(a.id, b.id);
        let [first, second, third] = [b"1", b"2", b"3"].map(|t| a.seal(t));
        assert_eq!(second.len(), 1 + OVERHEAD);
        assert_eq!(b.open(&second).unwrap(), b"2");
        // Repeated, too late, and sent back
        assert_eq!(
            [b.open(&second), b.open(&first), a.open(&third)],
            [const { None }; 3]
        );
        for i in 0..third.len() {
            let mut changed = third.clone();
            changed[i] ^= 1;
            assert_eq!(b.open(&changed), None, "byte {i}");
        }
        assert_eq!(b.open(&third).unwrap(), b"3");
        assert_eq!(a.open(&b.seal(b"back")).unwrap(), b"back");
        assert_eq!(b.open(&stream.seal(b"text")), None);
        assert!(
            [0, 8, 23, 24, 100]
                .iter()
                .all(|n| b.open(&vec![0xff; *n]).is_none())
        );
    }

    #[test]
    fn connections_have_different_keys() {
        let [(mut a, _), _] = connect("secret", "secret");
        let [_, (_, mut other)] = connect("secret", "secret");
        assert_eq!(open(&mut other, &a.seal(b"hello")), None);
    }

    #[test]
    fn broken_input_is_an_error() {
        for message in [&b""[..], b"x", &[0xff; 33], &[0; 1000]] {
            let exchange = Exchange::start("secret", true).0;
            assert!(exchange.finish(message, 1).is_err());
        }
        let [(_, mut opener), _] = connect("secret", "secret");
        for frame in [&[][..], &[5, 0], &[3, 0, 0, 0, 1, 2, 3], &[0xff; 100]] {
            assert_eq!(open(&mut opener, frame), None);
        }
    }
}
