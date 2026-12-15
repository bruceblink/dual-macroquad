#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
const MUL:u64=6364136223846793005; const INC:u64=1442695040888963407;
pub struct RandGenerator{state:AtomicU64}
impl RandGenerator{pub const fn new()->Self{Self{state:AtomicU64::new(0x4d595df4d0f33173)}} pub fn srand(&self,seed:u64){self.state.store(seed^0x9e3779b97f4a7c15,Ordering::Relaxed);let _=self.rand();} pub fn rand(&self)->u32{let old=self.state.load(Ordering::Relaxed);let next=old.wrapping_mul(MUL).wrapping_add(INC);self.state.store(next,Ordering::Relaxed);(next^(next>>29)^(next>>47))as u32} pub fn gen_range<T:RandomRange>(&self,low:T,high:T)->T{T::gen_range_with_state(self,low,high)}}
static GLOBAL_STATE:RandGenerator=RandGenerator::new();
#[inline]pub fn srand(seed:u64){GLOBAL_STATE.srand(seed)} #[inline]pub fn rand()->u32{GLOBAL_STATE.rand()}
pub trait RandomRange:Sized{fn gen_range(low:Self,high:Self)->Self{Self::gen_range_with_state(&GLOBAL_STATE,low,high)} fn gen_range_with_state(state:&RandGenerator,low:Self,high:Self)->Self;}
macro_rules! floats{($($t:ty),*)=>{$(impl RandomRange for $t{fn gen_range_with_state(s:&RandGenerator,l:Self,h:Self)->Self{l+(h-l)*(s.rand()as f64/4294967296.0)as $t}})*}} floats!(f32,f64);
macro_rules! ints{($($t:ty),*)=>{$(impl RandomRange for $t{fn gen_range_with_state(s:&RandGenerator,l:Self,h:Self)->Self{if h<=l{l}else{(l as i128+(s.rand()as u128%((h as i128-l as i128)as u128))as i128)as $t}}})*}} ints!(u8,u16,u32,u64,usize,i8,i16,i32,i64,isize);
#[inline]pub fn gen_range<T:RandomRange>(l:T,h:T)->T{GLOBAL_STATE.gen_range(l,h)}
pub struct SliceChooseIter<'a,T>{source:&'a[T],indices:alloc::vec::IntoIter<usize>}
impl<'a,T>Iterator for SliceChooseIter<'a,T>{type Item=&'a T;fn next(&mut self)->Option<Self::Item>{self.indices.next().and_then(|i|self.source.get(i))}}
pub trait ChooseRandom<T>{fn shuffle(&mut self){self.shuffle_with_state(&GLOBAL_STATE)} fn choose(&self)->Option<&T>{self.choose_with_state(&GLOBAL_STATE)} fn choose_mut(&mut self)->Option<&mut T>{self.choose_mut_with_state(&GLOBAL_STATE)} fn choose_multiple(&self,n:usize)->SliceChooseIter<T>{self.choose_multiple_with_state(&GLOBAL_STATE,n)} fn shuffle_with_state(&mut self,s:&RandGenerator);fn choose_with_state(&self,s:&RandGenerator)->Option<&T>;fn choose_mut_with_state(&mut self,s:&RandGenerator)->Option<&mut T>;fn choose_multiple_with_state(&self,s:&RandGenerator,n:usize)->SliceChooseIter<T>;}
impl<T>ChooseRandom<T> for[T]{fn shuffle_with_state(&mut self,s:&RandGenerator){for i in(1..self.len()).rev(){self.swap(i,s.gen_range(0usize,i+1))}}fn choose_with_state(&self,s:&RandGenerator)->Option<&T>{if self.is_empty(){None}else{self.get(s.gen_range(0,self.len()))}}fn choose_mut_with_state(&mut self,s:&RandGenerator)->Option<&mut T>{if self.is_empty(){None}else{let i=s.gen_range(0,self.len());self.get_mut(i)}}fn choose_multiple_with_state(&self,s:&RandGenerator,n:usize)->SliceChooseIter<T>{let mut x:Vec<usize>=(0..self.len()).collect();x.as_mut_slice().shuffle_with_state(s);x.truncate(n.min(x.len()));SliceChooseIter{source:self,indices:x.into_iter()}}}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_sequence_is_repeatable() {
        srand(42); let a = [rand(), rand(), rand()];
        srand(42); let b = [rand(), rand(), rand()];
        assert_eq!(a, b);
    }

    #[test]
    fn ranges_and_empty_choices_are_bounded() {
        srand(7);
        for _ in 0..128 { assert!((10..20).contains(&gen_range(10u32, 20u32))); }
        assert_eq!(gen_range(4u32, 4u32), 4);
        assert_eq!(gen_range(8u32, 3u32), 8);
        let empty: [u8; 0] = [];
        assert!(empty.choose().is_none());
        assert!(empty.choose_mut().is_none());
        assert_eq!(empty.choose_multiple(2).count(), 0);
    }

    #[test]
    fn shuffle_and_choose_multiple_are_valid() {
        srand(9);
        let mut values = [1, 2, 3, 4, 5];
        values.shuffle();
        let mut sorted = values;
        sorted.sort();
        assert_eq!(sorted, [1, 2, 3, 4, 5]);
        assert_eq!(values.choose_multiple(3).count(), 3);
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    #[test]
    fn float_ranges_and_choose_mut_are_covered() {
        srand(11);
        for _ in 0..64 { let v = gen_range(-1.0f32, 1.0f32); assert!((-1.0..1.0).contains(&v)); }
        let mut values = [1u8, 2, 3];
        let picked = values.choose_mut().expect("non-empty slice");
        *picked = 9;
        assert!(values.contains(&9));
    }
}
