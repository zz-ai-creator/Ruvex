//! Persistent owner, one mode per process. Build with --cfg baseline
//! for the original owner methods. Allocation warm-up is outside the timer.
#[cfg(not(baseline))]
use ruvex_sequence::Writable;
use ruvex_sequence::{
    BoundedVec, Buffers, FixedVec, Growable, InlineVec, PagedVec, PooledVec, ReusableVec, Sequence,
    StdVec,
};
use std::{hint::black_box, time::Instant};

fn measure(n: usize, mut fill: impl FnMut(&[u32]) -> u32) {
    let data = std::array::from_fn::<_, 128, _>(|i| i as u32 + 1);
    let src = &data[..n];
    let mut batch = || (0..131072).map(|_| fill(black_box(src))).sum::<u32>();
    let expect = 131072 * n as u32;
    assert_eq!(batch(), expect);
    let start = Instant::now();
    let sum = batch();
    let elapsed = start.elapsed().as_nanos();
    assert_eq!(sum, expect);
    println!("{n} {sum} {elapsed}");
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    for n in [1, 4, 8, 16, 32, 64, 128] {
        let mut pool = Buffers::new(2048);
        macro_rules! owner {
            ($v:expr) => {{
                let mut v = $v;
                measure(n, |s| {
                    v.clear();
                    for &x in s {
                        v.try_push(x).unwrap();
                    }
                    *black_box(&v).last().unwrap()
                })
            }};
        }
        #[cfg(not(baseline))]
        macro_rules! generate {
            ($v:expr) => {{
                let mut v = $v;
                measure(n, |s| {
                    v.clear();
                    let mut src = s.iter();
                    v.try_writer(s.len())
                        .unwrap()
                        .fill_with(|| *src.next().unwrap());
                    *black_box(&v).last().unwrap()
                })
            }};
        }
        match mode.as_str() {
            "standard" => owner!(StdVec::new()),
            "bounded" => owner!(BoundedVec::new(128)),
            "reusable" => owner!(ReusableVec::new(128, 512)),
            "inline" => owner!(InlineVec::<u32, 4>::new(128)),
            "fixed" => owner!(FixedVec::<u32, 128>::default()),
            "pooled" => owner!(PooledVec::new(&mut pool, 128, 128).unwrap()),
            "pages" | "retained" => {
                let mut v = PagedVec::<u32, 32>::new(128);
                #[cfg(baseline)]
                assert_eq!(mode, "pages");
                measure(n, |s| {
                    #[cfg(baseline)]
                    v.clear();
                    #[cfg(not(baseline))]
                    if mode == "pages" {
                        v.clear()
                    } else {
                        v.clear_retain(512)
                    }
                    for &x in s {
                        v.try_push(x).unwrap();
                    }
                    let v = black_box(&v);
                    *v.get(v.len() - 1).unwrap()
                })
            }
            #[cfg(not(baseline))]
            "fixed_batch" => generate!(FixedVec::<u32, 128>::default()),
            #[cfg(not(baseline))]
            "bounded_batch" => generate!(BoundedVec::new(128)),
            #[cfg(not(baseline))]
            "pooled_batch" => generate!(PooledVec::new(&mut pool, 128, 128).unwrap()),
            #[cfg(not(baseline))]
            "inline_batch" => generate!(InlineVec::<u32, 4>::new(128)),
            #[cfg(not(baseline))]
            "owned_checked" => {
                let mut owner = (Vec::new(), 128usize, 512usize);
                measure(n, |s| {
                    if owner.0.capacity() * size_of::<u32>() <= owner.2 {
                        owner.0.clear();
                    } else {
                        owner.0 = Vec::new();
                    }
                    for &x in s {
                        assert!(owner.0.len() < owner.1);
                        if owner.0.len() == owner.0.capacity() {
                            owner.0.try_reserve(1).unwrap();
                        }
                        owner.0.push(x);
                    }
                    *black_box(&owner).0.last().unwrap()
                })
            }
            #[cfg(not(baseline))]
            "bounded_checked" => {
                let mut owner = (Vec::new(), 128usize);
                measure(n, |s| {
                    owner.0.clear();
                    for &x in s {
                        assert!(owner.0.len() < owner.1);
                        if owner.0.len() == owner.0.capacity() {
                            owner.0.try_reserve(1).unwrap();
                        }
                        owner.0.push(x);
                    }
                    *black_box(&owner).0.last().unwrap()
                })
            }
            "checked" => {
                let mut v = Vec::new();
                measure(n, |s| {
                    v.clear();
                    for &x in s {
                        assert!(v.len() < 128);
                        if v.len() == v.capacity() {
                            v.try_reserve(1).unwrap();
                        }
                        v.push(x);
                    }
                    *black_box(&v).last().unwrap()
                })
            }
            "checked_batch" => {
                let mut v = Vec::new();
                measure(n, |s| {
                    v.clear();
                    assert!(s.len() <= 128);
                    v.try_reserve(s.len()).unwrap();
                    let mut src = s.iter();
                    v.resize_with(s.len(), || *src.next().unwrap());
                    *black_box(&v).last().unwrap()
                })
            }
            "array_batch" => {
                let mut v = ([0u32; 128], 0);
                measure(n, |s| {
                    v.1 = 0;
                    let mut src = s.iter();
                    for t in &mut v.0[..s.len()] {
                        *t = *src.next().unwrap();
                        v.1 += 1;
                    }
                    let v = black_box(&v);
                    v.0[v.1 - 1]
                })
            }
            _ => panic!("unknown owner"),
        }
    }
}
