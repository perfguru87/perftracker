//! The data of the tests. It comes from a fixed seed, so every run works on the same bytes
use std::fmt::Write;

/// xoshiro256**, seeded with splitmix64
#[derive(Debug, Clone)]
pub struct Rng([u64; 4]);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        };
        Self([next(), next(), next(), next()])
    }

    #[inline]
    pub fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// A number below `n`
    #[inline]
    pub fn below(&mut self, n: u64) -> u64 {
        ((u128::from(self.next()) * u128::from(n)) >> 64) as u64
    }

    pub fn fill(&mut self, bytes: &mut [u8]) {
        let mut chunks = bytes.chunks_exact_mut(8);
        for chunk in &mut chunks {
            chunk.copy_from_slice(&self.next().to_le_bytes());
        }
        let rest = chunks.into_remainder();
        let last = self.next().to_le_bytes();
        rest.copy_from_slice(&last[..rest.len()]);
    }
}

const WORDS: [&str; 32] = [
    "alpha", "bravo", "cache", "delta", "engine", "fabric", "gauge", "host", "index", "journal", "kernel", "latency", "memory", "node",
    "object", "page", "queue", "request", "socket", "thread", "update", "volume", "worker", "extent", "yield", "zone", "buffer", "commit",
    "driver", "frame", "handle", "packet",
];

/// A text like a log: words, numbers, and some bytes that do not repeat. gzip makes it about three times smaller
pub fn text(len: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut out = String::with_capacity(len + 64);
    while out.len() < len {
        match rng.below(8) {
            0 => _ = write!(out, "{:016x} ", rng.next()),
            1 => _ = write!(out, "{} ", rng.below(100_000)),
            2 => out.push('\n'),
            _ => {
                out.push_str(WORDS[rng.below(WORDS.len() as u64) as usize]);
                out.push(' ');
            }
        }
    }
    out.truncate(len);
    out.into_bytes()
}

/// A JSON document of about `len` bytes: records with numbers, texts with escapes, lists and inner objects
pub fn json(len: usize, seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let word = |rng: &mut Rng| WORDS[rng.below(WORDS.len() as u64) as usize];
    let mut out = String::with_capacity(len + 1024);
    out.push_str("{\"inventory\": [\n");
    let mut id = 0_u64;
    loop {
        id += 1;
        _ = writeln!(
            out,
            "  {{\"id\": {id}, \"kind\": \"{}\", \"rev\": {}, \"active\": {},",
            word(&mut rng),
            rng.below(1000),
            rng.below(2) == 0
        );
        _ = writeln!(
            out,
            "   \"name\": \"{} {} \\\"{}\\\"\", \"note\": \"{} \\u00e9 é\\n{}\",",
            word(&mut rng),
            word(&mut rng),
            word(&mut rng),
            word(&mut rng),
            word(&mut rng)
        );
        out.push_str("   \"values\": [");
        for n in 0..rng.below(6) + 1 {
            _ = write!(out, "{}{}.{:03}", if n == 0 { "" } else { ", " }, rng.below(100_000), rng.below(1000));
        }
        let parent = if rng.below(3) == 0 { "null".to_owned() } else { rng.below(id).to_string() };
        _ = write!(
            out,
            "],\n   \"parent\": {parent}, \"at\": {{\"x\": -{}, \"y\": {}e-{}, \"tags\": [\"{}\", \"{}\"], \"hash\": \"{:016x}\"}}}}",
            rng.below(1_000_000),
            rng.below(10_000),
            rng.below(9),
            word(&mut rng),
            word(&mut rng),
            rng.next()
        );
        if out.len() >= len {
            break;
        }
        out.push_str(",\n");
    }
    out.push_str("\n]}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_is_always_the_same() {
        assert_eq!(text(4096, 7), text(4096, 7));
        assert_ne!(text(4096, 7), text(4096, 8));
        assert_eq!(json(4096, 1), json(4096, 1));
        // The first numbers of xoshiro256** with the seed 1: a change of them changes all data, and so the benchmark
        let mut rng = Rng::new(1);
        assert_eq!([rng.next(), rng.next()], [12_966_619_160_104_079_557, 9_600_361_134_598_540_522]);
    }

    #[test]
    fn a_number_is_below_its_limit() {
        let mut rng = Rng::new(3);
        assert!((0..10_000).all(|_| rng.below(10) < 10));
        let mut bytes = [0_u8; 13];
        rng.fill(&mut bytes);
        assert!(bytes.iter().any(|b| *b != 0));
    }
}
