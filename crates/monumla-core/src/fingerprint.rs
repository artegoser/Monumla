//! Shared in-process identities without walking the value twice.
use foldhash::quality::{FixedState, FoldHasher};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{BuildHasher, Hash, Hasher},
};

struct FingerprintHasher {
    low: DefaultHasher,
    high: DefaultHasher,
    pending: [u8; 64],
    len: usize,
}

impl FingerprintHasher {
    fn flush(&mut self) {
        if self.len != 0 {
            let bytes = &self.pending[..self.len];
            self.low.write(bytes);
            self.high.write(bytes);
            self.len = 0;
        }
    }
}

impl Hasher for FingerprintHasher {
    #[inline]
    fn finish(&self) -> u64 {
        if self.len == 0 {
            return self.low.finish();
        }
        let mut low = self.low.clone();
        low.write(&self.pending[..self.len]);
        low.finish()
    }

    // DefaultHasher is byte-wise: the default integer/string writes preserve
    // its encoding. Compatibility tests guard both supported toolchains.
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        if bytes.len() > self.pending.len() - self.len {
            self.flush();
            if bytes.len() > self.pending.len() {
                self.low.write(bytes);
                self.high.write(bytes);
                return;
            }
        }
        let end = self.len + bytes.len();
        self.pending[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

/// Deterministic in-process identity, independent of pointer addresses.
/// Not a portable file hash or a cryptographic digest.
pub fn fingerprint(value: &impl Hash) -> u128 {
    let mut hasher = FingerprintHasher {
        low: DefaultHasher::new(),
        high: DefaultHasher::new(),
        pending: [0; 64],
        len: 0,
    };
    0x9e37_79b9_7f4a_7c15_u64.hash(&mut hasher.high);
    value.hash(&mut hasher);
    hasher.flush();
    u128::from(hasher.low.finish()) | (u128::from(hasher.high.finish()) << 64)
}

struct SemanticHasher {
    low: FoldHasher<'static>,
    high: FoldHasher<'static>,
}

macro_rules! write_semantic_numbers {
    ($($method:ident: $number:ty),* $(,)?) => {
        $(
            #[inline]
            fn $method(&mut self, value: $number) {
                self.low.$method(value);
                self.high.$method(value);
            }
        )*
    };
}

impl Hasher for SemanticHasher {
    fn finish(&self) -> u64 {
        self.low.finish()
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.low.write(bytes);
        self.high.write(bytes);
    }

    write_semantic_numbers!(
        write_u8: u8,
        write_u16: u16,
        write_u32: u32,
        write_u64: u64,
        write_u128: u128,
        write_usize: usize,
    );
}

/// Identity for speculative states and history in the current process.
/// The public fingerprint encoding is independent of this implementation.
pub(crate) fn semantic_fingerprint(value: &impl Hash) -> u128 {
    const LOW: FixedState = FixedState::with_seed(0x9e37_79b9_7f4a_7c15);
    const HIGH: FixedState = FixedState::with_seed(0xc2b2_ae3d_27d4_eb4f);
    let mut hasher = SemanticHasher {
        low: LOW.build_hasher(),
        high: HIGH.build_hasher(),
    };
    value.hash(&mut hasher);
    u128::from(hasher.low.finish()) | (u128::from(hasher.high.finish()) << 64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{StateMap, StateValue};

    fn two_pass(value: &impl Hash) -> u128 {
        let mut low = DefaultHasher::new();
        value.hash(&mut low);
        let mut high = DefaultHasher::new();
        0x9e37_79b9_7f4a_7c15_u64.hash(&mut high);
        value.hash(&mut high);
        u128::from(low.finish()) | (u128::from(high.finish()) << 64)
    }

    fn semantic_two_pass(value: &impl Hash) -> u128 {
        let low = FixedState::with_seed(0x9e37_79b9_7f4a_7c15).hash_one(value);
        let high = FixedState::with_seed(0xc2b2_ae3d_27d4_eb4f).hash_one(value);
        u128::from(low) | (u128::from(high) << 64)
    }

    struct PrimitiveWrites;
    impl Hash for PrimitiveWrites {
        fn hash<H: Hasher>(&self, h: &mut H) {
            h.write(b"prefix\0");
            h.write_u8(u8::MAX);
            h.write_u16(u16::MAX);
            h.write_u32(u32::MAX);
            h.write_u64(u64::MAX);
            h.write_u128(u128::MAX);
            h.write_usize(usize::MAX);
            h.write_i8(i8::MIN);
            h.write_i16(i16::MIN);
            h.write_i32(i32::MIN);
            h.write_i64(i64::MIN);
            h.write_i128(i128::MIN);
            h.write_isize(isize::MIN);
            "prefix-free string 🦀".hash(h);
            h.write(&[]);
        }
    }

    #[test]
    fn single_walk_matches_two_pass_primitive_and_prefix_encodings() {
        assert_eq!(fingerprint(&PrimitiveWrites), two_pass(&PrimitiveWrites));
        assert_eq!(
            semantic_fingerprint(&PrimitiveWrites),
            semantic_two_pass(&PrimitiveWrites)
        );
        for length in 0..512 {
            let bytes: Vec<_> = (0..length).map(|i| i as u8).collect();
            assert_eq!(fingerprint(&bytes), two_pass(&bytes));
            let text = "x\0🦀".repeat(length);
            assert_eq!(fingerprint(&text), two_pass(&text));
        }
        for strings in [("a", "bc"), ("ab", "c"), ("", "abc")] {
            assert_eq!(fingerprint(&strings), two_pass(&strings));
        }
    }

    #[test]
    fn finish_reads_the_buffer_without_consuming_it() {
        let mut actual = FingerprintHasher {
            low: DefaultHasher::new(),
            high: DefaultHasher::new(),
            pending: [0; 64],
            len: 0,
        };
        let mut expected = DefaultHasher::new();
        for bytes in [&[1; 38][..], &[2; 26], &[], &[3; 63], &[4; 99], &[5; 2]] {
            actual.write(bytes);
            expected.write(bytes);
            assert_eq!(actual.finish(), expected.finish());
        }
        actual.flush();
        assert_eq!(actual.finish(), expected.finish());
    }

    #[test]
    fn single_walk_preserves_nested_state_fingerprints() {
        let mut nested = StateMap::new();
        for i in 0..32_u64 {
            nested.insert(format!("key-{i}"), i);
        }
        let values = vec![
            StateValue::Bool(true),
            StateValue::I64(i64::MIN),
            StateValue::U64(u64::MAX),
            StateValue::F64(-0.0),
            StateValue::F64(f64::INFINITY),
            StateValue::F64(f64::NAN),
            StateValue::String("nested\0value".into()),
            StateValue::Map(nested),
        ];
        let mut state = StateMap::new();
        for (index, value) in values.iter().enumerate() {
            assert_eq!(fingerprint(value), two_pass(value));
            state.insert(index.to_string(), value.clone());
            state.insert("list", values.clone());
            assert_eq!(fingerprint(&state), two_pass(&state));
            assert_eq!(semantic_fingerprint(&state), semantic_two_pass(&state));
        }
        assert_eq!(
            fingerprint(&StateValue::F64(0.0)),
            fingerprint(&StateValue::F64(-0.0))
        );
    }
}
