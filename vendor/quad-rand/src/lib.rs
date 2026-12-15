#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

const STEP: u64 = 0x9e3779b97f4a7c15;

/// Non-cryptographic generator; each draw reserves a distinct counter value.
pub struct RandGenerator {
    state: AtomicU64,
}

impl Default for RandGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl RandGenerator {
    pub const fn new() -> Self {
        Self {
            state: AtomicU64::new(0x4d595df4d0f33173),
        }
    }

    pub fn srand(&self, seed: u64) {
        self.state.store(seed, Ordering::Relaxed);
    }

    fn next_u64(&self) -> u64 {
        let mut z = self
            .state
            .fetch_add(STEP, Ordering::Relaxed)
            .wrapping_add(STEP);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub fn rand(&self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    fn below(&self, span: u64) -> u64 {
        let threshold = span.wrapping_neg() % span;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % span;
            }
        }
    }

    pub fn gen_range<T: RandomRange>(&self, low: T, high: T) -> T {
        T::gen_range_with_state(self, low, high)
    }
}

static GLOBAL_STATE: RandGenerator = RandGenerator::new();

pub fn srand(seed: u64) {
    GLOBAL_STATE.srand(seed)
}
pub fn rand() -> u32 {
    GLOBAL_STATE.rand()
}
pub fn gen_range<T: RandomRange>(low: T, high: T) -> T {
    GLOBAL_STATE.gen_range(low, high)
}

pub trait RandomRange: Sized {
    fn gen_range(low: Self, high: Self) -> Self {
        Self::gen_range_with_state(&GLOBAL_STATE, low, high)
    }
    fn gen_range_with_state(state: &RandGenerator, low: Self, high: Self) -> Self;
}

macro_rules! floats {
    ($($t:ty),*) => {$(
        impl RandomRange for $t {
            fn gen_range_with_state(s: &RandGenerator, l: Self, h: Self) -> Self {
                if !l.is_finite() || !h.is_finite() || h <= l { return l; }
                let unit = (s.next_u64() >> 11) as f64 / 9007199254740992.0;
                let value = ((l as f64) * (1.0 - unit) + (h as f64) * unit) as $t;
                if value >= l && value < h { value } else { l }
            }
        }
    )*}
}
floats!(f32, f64);

macro_rules! ints {
    ($($t:ty),*) => {$(
        impl RandomRange for $t {
            fn gen_range_with_state(s: &RandGenerator, l: Self, h: Self) -> Self {
                if h <= l { l } else {
                    let span = (h as i128 - l as i128) as u64;
                    (l as i128 + s.below(span) as i128) as $t
                }
            }
        }
    )*}
}
ints!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

pub struct SliceChooseIter<'a, T> {
    source: &'a [T],
    indices: alloc::vec::IntoIter<usize>,
}

impl<'a, T> Iterator for SliceChooseIter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.indices.next().and_then(|i| self.source.get(i))
    }
}

pub trait ChooseRandom<T> {
    fn shuffle(&mut self) {
        self.shuffle_with_state(&GLOBAL_STATE)
    }
    fn choose(&self) -> Option<&T> {
        self.choose_with_state(&GLOBAL_STATE)
    }
    fn choose_mut(&mut self) -> Option<&mut T> {
        self.choose_mut_with_state(&GLOBAL_STATE)
    }
    fn choose_multiple(&self, n: usize) -> SliceChooseIter<'_, T> {
        self.choose_multiple_with_state(&GLOBAL_STATE, n)
    }
    fn shuffle_with_state(&mut self, s: &RandGenerator);
    fn choose_with_state(&self, s: &RandGenerator) -> Option<&T>;
    fn choose_mut_with_state(&mut self, s: &RandGenerator) -> Option<&mut T>;
    fn choose_multiple_with_state(&self, s: &RandGenerator, n: usize) -> SliceChooseIter<'_, T>;
}

impl<T> ChooseRandom<T> for [T] {
    fn shuffle_with_state(&mut self, s: &RandGenerator) {
        for i in (1..self.len()).rev() {
            self.swap(i, s.gen_range(0usize, i + 1));
        }
    }
    fn choose_with_state(&self, s: &RandGenerator) -> Option<&T> {
        self.get(s.gen_range(0, self.len()))
    }
    fn choose_mut_with_state(&mut self, s: &RandGenerator) -> Option<&mut T> {
        let i = s.gen_range(0, self.len());
        self.get_mut(i)
    }
    fn choose_multiple_with_state(&self, s: &RandGenerator, n: usize) -> SliceChooseIter<'_, T> {
        let mut indices: Vec<usize> = (0..self.len()).collect();
        indices.shuffle_with_state(s);
        indices.truncate(n.min(indices.len()));
        SliceChooseIter {
            source: self,
            indices: indices.into_iter(),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::thread;

    #[test]
    fn seeded_sequence_is_repeatable() {
        let s = RandGenerator::new();
        s.srand(42);
        let a = [s.rand(), s.rand(), s.rand()];
        s.srand(42);
        assert_eq!(a, [s.rand(), s.rand(), s.rand()]);
    }

    #[test]
    fn full_width_and_float_ranges() {
        let s = RandGenerator::new();
        let mut wide = false;
        for _ in 0..1024 {
            wide |= s.gen_range(0u64, u64::MAX) > u32::MAX as u64;
            assert!((i64::MIN..i64::MAX).contains(&s.gen_range(i64::MIN, i64::MAX)));
            assert!((10..20).contains(&s.gen_range(10u32, 20)));
            assert!((-1.0..1.0).contains(&s.gen_range(-1.0f32, 1.0)));
            assert_eq!(
                s.gen_range(1.0f32, f32::from_bits(1.0f32.to_bits() + 1)),
                1.0
            );
        }
        assert!(wide);
        assert_eq!(s.gen_range(4u32, 4), 4);
        assert_eq!(s.gen_range(8u32, 3), 8);
    }

    #[test]
    fn slice_operations_are_bounded() {
        let s = RandGenerator::new();
        let mut empty: [u8; 0] = [];
        assert!(empty.choose_with_state(&s).is_none());
        assert!(empty.choose_mut_with_state(&s).is_none());
        assert_eq!(empty.choose_multiple_with_state(&s, 2).count(), 0);
        let mut values = [1, 2, 3, 4, 5];
        values.shuffle_with_state(&s);
        let mut sorted = values;
        sorted.sort();
        assert_eq!(sorted, [1, 2, 3, 4, 5]);
        let mut picked: Vec<_> = values.choose_multiple_with_state(&s, 9).copied().collect();
        picked.sort();
        assert_eq!(picked, sorted);
        *values.choose_mut_with_state(&s).unwrap() = 9;
        assert!(values.contains(&9));
    }

    #[test]
    fn concurrent_draws_match_serial_counter() {
        let s = RandGenerator::new();
        s.srand(12);
        let mut actual = thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| (0..1024).map(|_| s.next_u64()).collect::<Vec<_>>()))
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        s.srand(12);
        let mut expected: Vec<_> = (0..4096).map(|_| s.next_u64()).collect();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected);
    }
}
