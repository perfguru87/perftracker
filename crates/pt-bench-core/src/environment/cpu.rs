//! The CPU tests: every worker computes on its own data, the system is not asked for anything.
//!
//! They must measure the CPU, and not the memory around it. So the data that a test reads again and again fits into the
//! cache of one core, see `CACHED`, and a test allocates nothing while it is measured, or only a few small pieces. A test
//! that reads megabytes at gigabytes per second is a test of the memory: many workers together ask for more than the memory
//! can give, and then the score says how fast the memory is. gzip reads a large text, but only at tens of megabytes per
//! second, and its own tables are what it works on.
use std::fmt;
use std::hint::black_box;

use blowfish::Blowfish;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
use md5::{Digest, Md5};
use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, Pkcs1v15Encrypt, PrivateKey, PublicKey};
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use sha2::Sha256;

use crate::data::{self, Rng};
use crate::error::BenchError;
use crate::workload::{Context, KIB, MIB, Pulse, Task, TestDef, Workload};

pub fn tests() -> Vec<Box<dyn Workload>> {
    vec![
        Box::new(Spin),
        Box::new(Gzip),
        Box::new(IntMix),
        Box::new(BlowfishCbc),
        Box::new(Rsa { decrypt: false }),
        Box::new(Rsa { decrypt: true }),
        Box::new(Hash { md5: true }),
        Box::new(Hash { md5: false }),
        Box::new(Json),
    ]
}

/// The size of the data that a test reads again and again. The cache of the second level of one core is 256 KiB or more
/// in every CPU of the last years, so this data never comes from the memory
const CACHED: usize = 64 * KIB as usize;

/// A task of threads that share nothing but read-only data
struct Each<F> {
    workers: usize,
    work: F,
}

impl<F: Fn(usize, &Pulse<'_>) -> Result<(), BenchError> + Send + Sync> Task for Each<F> {
    fn threads(&self) -> usize {
        self.workers
    }

    fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError> {
        (self.work)(thread, pulse)
    }
}

pub fn each<F: Fn(usize, &Pulse<'_>) -> Result<(), BenchError> + Send + Sync + 'static>(workers: u32, work: F) -> Box<dyn Task> {
    Box::new(Each { workers: workers as usize, work })
}

/// The shortest loop: three shifts and three xors of a register
struct Spin;

impl Workload for Spin {
    fn def(&self) -> TestDef {
        TestDef { id: "spin", title: "loop of register operations", unit: "M iter/s", per: 1e6, weight: 0.5, nominal: 500.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        const BATCH: u64 = 1 << 18;
        Ok(each(workers, |thread, pulse| {
            let mut x = 0x2545_F491_4F6C_DD1D ^ (thread as u64 + 1);
            while pulse.running() {
                for _ in 0..BATCH {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                }
                black_box(x);
                pulse.add(BATCH);
            }
            Ok(())
        }))
    }
}

/// gzip with the best compression: the DEFLATE of miniz_oxide and the CRC-32 of the gzip format
struct Gzip;

impl Workload for Gzip {
    fn def(&self) -> TestDef {
        TestDef { id: "gzip", title: "gzip -9 of 16 MiB of text", unit: "MiB/s", per: MIB as f64, weight: 1.0, nominal: 20.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        const PIECE: usize = 64 * KIB as usize;
        let text = data::text(16 * MIB as usize, 0x677A_6970);
        Ok(each(workers, move |_, pulse| {
            let mut compressor = CompressorOxide::new(create_comp_flags_from_zip_params(9, 0, 0));
            let mut out = vec![0_u8; PIECE * 2];
            while pulse.running() {
                compressor.reset();
                let mut crc = crc32fast::Hasher::new();
                let pieces = text.len().div_ceil(PIECE);
                for (n, piece) in text.chunks(PIECE).enumerate() {
                    if !pulse.running() {
                        return Ok(());
                    }
                    crc.update(piece);
                    let flush = if n + 1 == pieces { TDEFLFlush::Finish } else { TDEFLFlush::None };
                    let mut rest = piece;
                    loop {
                        let (status, read, _) = compress(&mut compressor, rest, &mut out, flush);
                        rest = &rest[read..];
                        match status {
                            TDEFLStatus::Done => break,
                            TDEFLStatus::Okay if rest.is_empty() && flush == TDEFLFlush::None => break,
                            TDEFLStatus::Okay => {}
                            _ => return Err(BenchError::Failed("the compressor reported an error".into())),
                        }
                    }
                    pulse.add(piece.len() as u64);
                }
                black_box(crc.finalize());
            }
            Ok(())
        }))
    }
}

/// What ordinary programs do: records, short strings, branches, small arrays and integer arithmetic
struct IntMix;

#[derive(Clone, Copy)]
struct Record {
    next: u8,
    kind: u8,
    value: i64,
    text: [u8; 30],
}

struct Mix {
    records: [Record; 64],
    table: [i32; 128],
    at: usize,
    sum: i64,
}

impl Mix {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mut records = [Record { next: 0, kind: 0, value: 0, text: [0; 30] }; 64];
        for (n, record) in records.iter_mut().enumerate() {
            record.next = ((n * 37 + 11) % 64) as u8;
            record.kind = (rng.next() % 5) as u8;
            record.value = (rng.next() % 1000) as i64;
            rng.fill(&mut record.text);
            record.text.iter_mut().for_each(|b| *b = b'A' + *b % 26);
        }
        Self { records, table: [1; 128], at: 0, sum: 0 }
    }

    #[inline(never)]
    fn compare(a: &[u8; 30], b: &[u8; 30]) -> i64 {
        a.iter().zip(b).find(|(x, y)| x != y).map_or(0, |(x, y)| i64::from(*x) - i64::from(*y))
    }

    #[inline(never)]
    fn step(&mut self) {
        let record = self.records[self.at];
        let next = usize::from(record.next);
        let order = Self::compare(&record.text, &self.records[next].text);
        let slot = (record.value as usize + self.at) % 128;
        match record.kind {
            0 => self.sum += order + i64::from(self.table[slot]),
            1 => {
                self.records[next].text = record.text;
                self.records[next].text[self.at % 30] = b'A' + (self.sum.unsigned_abs() % 26) as u8;
            }
            2 => self.table[slot] = self.table[slot].wrapping_mul(3).wrapping_add(order as i32) % 9973,
            3 => self.sum = (self.sum ^ (record.value << 3)).wrapping_add(i64::from(self.table[slot] / 7)),
            _ => self.records[self.at].value = (record.value * 5 + order.signum() + 7) % 1000,
        }
        self.records[self.at].kind = ((u64::from(record.kind) + self.sum.unsigned_abs()) % 5) as u8;
        self.at = next;
    }
}

impl Workload for IntMix {
    fn def(&self) -> TestDef {
        TestDef { id: "intmix", title: "records, strings and branches", unit: "M steps/s", per: 1e6, weight: 1.0, nominal: 100.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        const BATCH: u64 = 1 << 14;
        Ok(each(workers, |_, pulse| {
            let mut mix = Mix::new(0x696E_746D_6978);
            while pulse.running() {
                for _ in 0..BATCH {
                    mix.step();
                }
                black_box(mix.sum);
                pulse.add(BATCH);
            }
            Ok(())
        }))
    }
}

/// Blowfish in the CBC mode. Every block of 4 KiB gets a new key, and the setup of a key is most of the work
struct BlowfishCbc;

impl Workload for BlowfishCbc {
    fn def(&self) -> TestDef {
        TestDef { id: "blowfish", title: "Blowfish-CBC, a new key per 4 KiB", unit: "MiB/s", per: MIB as f64, weight: 1.0, nominal: 20.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        Ok(each(workers, |_, pulse| {
            let mut rng = Rng::new(0x62_6C6F_7766);
            let mut key = [0_u8; 56];
            let iv = [0x5A_u8; 8];
            let mut block = vec![0_u8; 4 * KIB as usize];
            rng.fill(&mut block);
            while pulse.running() {
                rng.fill(&mut key);
                let cipher =
                    cbc::Encryptor::<Blowfish>::new_from_slices(&key, &iv).map_err(|e| BenchError::failed("the key of Blowfish", e))?;
                let len = block.len();
                cipher.encrypt_padded::<NoPadding>(&mut block, len).map_err(|e| BenchError::failed("Blowfish", e))?;
                pulse.add(len as u64);
            }
            black_box(&block);
            Ok(())
        }))
    }
}

/// The primes of the RSA key of the tests, 1024 bits each. They are public, never use them for anything else: a fixed key
/// makes every run do the same arithmetic
const RSA_P: &str = "e9168bdbca46657198f9d630265ba16973544f28074b900c1872bb54090de02637cc3e45139b626bec1f24fae6f8f22dea71a7e428594f31ff8f5c1453174ffc53a525f1d0ab4fe74c952656857cfbe1dac2b4ab8ca5f254dcd327507adddcaa972fe4e034211a4d5942bfda387153c5eaaa2d8c2aa5d1704c9a85056a5b9f67";
const RSA_Q: &str = "b972ece4dd3ccc07b9f5fc63603d1de87a68a71c62058c18aa6b07a55d328eed765ed9883b7e930178c67d5d16077d63b42296319f0085775546370b5e699ed167315ab8add26a14b727457ac3addc57fb1ed3dc0fd6ba123c6bf7077bff2f3a11912e57bcc234790d12f3cbdb552a61c62b289acca7992b3c3baf3ea7bab119";

/// The largest message of a 2048-bit key with the padding of PKCS#1 v1.5
const RSA_MESSAGE: usize = 245;

fn rsa_key() -> Result<PrivateKey, BenchError> {
    let prime =
        |hex: &str| BoxedUint::from_be_hex(hex, 1024).into_option().ok_or_else(|| BenchError::Failed("a prime of the RSA key".into()));
    let mut key =
        PrivateKey::from_p_q(prime(RSA_P)?, prime(RSA_Q)?, BoxedUint::from(65537_u64)).map_err(|e| BenchError::failed("the RSA key", e))?;
    key.precompute().map_err(|e| BenchError::failed("the RSA key", e))?;
    if key.size() != 256 {
        return Err(BenchError::Failed("the RSA key must have 2048 bits".into()));
    }
    Ok(key)
}

/// The padding of an encryption needs random bytes. They come from the fixed seed, so every run pads in the same way
struct PaddingRng(Rng);

impl rand_core::TryRng for PaddingRng {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(self.0.next() as u32)
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok(self.0.next())
    }

    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.0.fill(bytes);
        Ok(())
    }
}

// The trait only marks the generators that the library accepts. Nothing here is a secret
impl rand_core::TryCryptoRng for PaddingRng {}

/// RSA with a 2048-bit key: the operation with the public key, or the much longer one with the private key
struct Rsa {
    decrypt: bool,
}

impl Workload for Rsa {
    fn def(&self) -> TestDef {
        if self.decrypt {
            TestDef { id: "rsa-decrypt", title: "RSA-2048, private key operation", unit: "ops/s", per: 1.0, weight: 0.5, nominal: 500.0 }
        } else {
            TestDef { id: "rsa-encrypt", title: "RSA-2048, public key operation", unit: "K ops/s", per: 1e3, weight: 0.5, nominal: 10.0 }
        }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let key = rsa_key()?;
        let public: PublicKey = key.to_public_key();
        let mut message = [0_u8; RSA_MESSAGE];
        Rng::new(0x72_7361).fill(&mut message);
        let secret = public.encrypt(&mut PaddingRng(Rng::new(1)), Pkcs1v15Encrypt, &message).map_err(|e| BenchError::failed("RSA", e))?;
        if key.decrypt(Pkcs1v15Encrypt, &secret).map_err(|e| BenchError::failed("RSA", e))? != message {
            return Err(BenchError::Failed("RSA does not decrypt what it has encrypted".into()));
        }
        let decrypt = self.decrypt;
        Ok(each(workers, move |thread, pulse| {
            let mut rng = PaddingRng(Rng::new(thread as u64));
            while pulse.running() {
                if decrypt {
                    black_box(key.decrypt(Pkcs1v15Encrypt, &secret).map_err(|e| BenchError::failed("RSA", e))?);
                } else {
                    black_box(public.encrypt(&mut rng, Pkcs1v15Encrypt, &message).map_err(|e| BenchError::failed("RSA", e))?);
                }
                pulse.add(1);
            }
            Ok(())
        }))
    }
}

/// A digest of a block that stays in the cache
struct Hash {
    md5: bool,
}

impl Workload for Hash {
    fn def(&self) -> TestDef {
        if self.md5 {
            TestDef { id: "md5", title: "MD5 of 64 KiB blocks", unit: "MiB/s", per: MIB as f64, weight: 0.5, nominal: 500.0 }
        } else {
            TestDef { id: "sha256", title: "SHA-256 of 64 KiB blocks", unit: "MiB/s", per: MIB as f64, weight: 0.5, nominal: 400.0 }
        }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        // So many blocks between two looks at the clock of the harness: 1 MiB
        const BATCH: usize = 16;
        let md5 = self.md5;
        Ok(each(workers, move |_, pulse| {
            let mut block = vec![0_u8; CACHED];
            Rng::new(0x6861_7368).fill(&mut block);
            while pulse.running() {
                for _ in 0..BATCH {
                    if md5 {
                        black_box(Md5::digest(black_box(&block)));
                    } else {
                        black_box(Sha256::digest(black_box(&block)));
                    }
                }
                pulse.add((BATCH * CACHED) as u64);
            }
            Ok(())
        }))
    }
}

/// Reads every value of a JSON document, as a server reads a request. The parser is serde_json. The numbers are converted
/// and the texts are checked and unescaped, but nothing is kept: the values are only counted, so the allocator has no work
struct Json;

#[derive(Default)]
struct Tally {
    values: u64,
    sum: u64,
}

impl Tally {
    fn add(&mut self, value: u64) {
        self.values += 1;
        self.sum = self.sum.rotate_left(5) ^ value;
    }
}

/// Goes through a value and all values inside of it
struct Walk<'a>(&'a mut Tally);

impl<'de> DeserializeSeed<'de> for Walk<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Walk<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value of JSON")
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        self.0.add(u64::from(value));
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        self.0.add(value as u64);
        Ok(())
    }

    fn visit_u64<E>(self, value: u64) -> Result<(), E> {
        self.0.add(value);
        Ok(())
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        self.0.add(value.to_bits());
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        self.0.add(value.len() as u64);
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.0.add(0);
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(Walk(&mut *self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while map.next_key_seed(Walk(&mut *self.0))?.is_some() {
            map.next_value_seed(Walk(&mut *self.0))?;
        }
        Ok(())
    }
}

/// Parses the whole document, and tells how many values it has
fn walk(document: &[u8], tally: &mut Tally) -> Result<(), BenchError> {
    let mut parser = serde_json::Deserializer::from_slice(document);
    Walk(tally).deserialize(&mut parser).and_then(|()| parser.end()).map_err(|e| BenchError::failed("the JSON document", e))
}

impl Workload for Json {
    fn def(&self) -> TestDef {
        TestDef { id: "json", title: "parsing of a 64 KiB JSON document", unit: "MiB/s", per: MIB as f64, weight: 1.0, nominal: 300.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let document = data::json(CACHED, 0x6A73_6F6E).into_bytes();
        walk(&document, &mut Tally::default())?;
        Ok(each(workers, move |_, pulse| {
            // Every worker has its own copy, as it has its own request
            let document = document.clone();
            let mut tally = Tally::default();
            while pulse.running() {
                walk(black_box(&document), &mut tally)?;
                pulse.add(document.len() as u64);
            }
            black_box(tally.sum);
            Ok(())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rsa_key_is_valid() {
        let key = rsa_key().unwrap();
        key.validate().unwrap();
        assert_eq!(key.size() * 8, 2048);
    }

    #[test]
    fn the_integer_mix_always_computes_the_same() {
        let run = || {
            let mut mix = Mix::new(1);
            (0..100_000).for_each(|_| mix.step());
            (mix.sum, mix.at, mix.table.iter().map(|v| i64::from(*v)).sum::<i64>())
        };
        assert_eq!(run(), run());
        let mut kinds = [0; 5];
        let mut mix = Mix::new(1);
        for _ in 0..10_000 {
            kinds[usize::from(mix.records[mix.at].kind)] += 1;
            mix.step();
        }
        assert!(kinds.iter().all(|k| *k > 100), "every branch must run: {kinds:?}");
    }

    #[test]
    fn the_json_document_is_valid_and_fully_read() {
        let document = data::json(CACHED, 5);
        assert!((CACHED..CACHED + 1024).contains(&document.len()), "{}", document.len());
        // The parser of the test and the usual one see the same values: every key, number, text, flag and null
        fn count(value: &serde_json::Value) -> u64 {
            match value {
                serde_json::Value::Array(list) => list.iter().map(count).sum(),
                serde_json::Value::Object(map) => map.values().map(count).sum::<u64>() + map.len() as u64,
                _ => 1,
            }
        }
        let value: serde_json::Value = serde_json::from_str(&document).unwrap();
        let mut tally = Tally::default();
        walk(document.as_bytes(), &mut tally).unwrap();
        assert_eq!(tally.values, count(&value));
        let records = value["inventory"].as_array().unwrap();
        assert!(records.len() > 100 && records[0]["note"].as_str().unwrap().contains("\u{e9} \u{e9}\n"), "{}", records[0]);
        assert!(walk(&document.as_bytes()[..document.len() - 3], &mut tally).is_err());
    }

    #[test]
    fn a_digest_is_the_known_one() {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&Md5::digest(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
    }
}
