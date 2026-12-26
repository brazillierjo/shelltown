//! Random identifiers. Everything comes from the system generator.
use std::io::Read;

/// `n` random bytes as hexadecimal. Without a source of randomness the engine cannot safely continue: it stops.
pub fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    let mut file = std::fs::File::open("/dev/urandom").expect("/dev/urandom missing");
    file.read_exact(&mut bytes).expect("reading /dev/urandom");
    let mut out = String::with_capacity(n * 2);
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(b & 0xf), 16).unwrap_or('0'));
    }
    out
}
