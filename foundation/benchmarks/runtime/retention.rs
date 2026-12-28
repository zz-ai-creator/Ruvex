//! Typed storage probe. Build one implementation at a time, see RUNTIME.md.
use std::{hint::black_box, time::Instant};

fn run<T, P>(
    p: &mut P,
    n: usize,
    live: usize,
    rolling: bool,
    mut make: impl FnMut(&mut P, &[u32]) -> T,
    mut read: impl FnMut(&P, &T) -> u32,
    mut release: impl FnMut(&mut P, T),
) {
    let data = std::array::from_fn::<_, 128, _>(|i| i as u32 + 1);
    let mut held = Vec::with_capacity(live);
    let width = |i: usize| {
        if n == 0 {
            [5, 17, 8, 13, 32, 63, 96, 128][i & 7]
        } else {
            n
        }
    };
    let mut group = |p: &mut P| {
        let mut total = 0u32;
        if rolling {
            for i in 0..live {
                let v = make(p, black_box(&data[..width(i)]));
                if held.len() == live {
                    let old = std::mem::replace(&mut held[i], v);
                    total += read(p, black_box(&old));
                    release(p, old);
                } else {
                    held.push(v);
                }
            }
        } else {
            for i in 0..live {
                held.push(make(p, black_box(&data[..width(i)])));
            }
            for v in black_box(&held) {
                total += read(p, v);
            }
            for v in held.drain(..) {
                release(p, v);
            }
        }
        total
    };
    let expect = (0..live).map(|i| width(i) as u32).sum::<u32>();
    for _ in 0..3 {
        black_box(group(p));
    }
    let count = 65536 / live;
    let mut sum = 0;
    let start = Instant::now();
    for _ in 0..count {
        sum += group(p);
    }
    let ns = start.elapsed().as_nanos();
    assert_eq!(sum, count as u32 * expect);
    for v in held {
        release(p, v);
    }
    println!("{n} {live} {} {sum} {ns}", u8::from(rolling));
}
fn main() {
    for rolling in [false, true] {
        for n in [8, 16, 32, 64, 96, 128, 0] {
            for live in [1, 8, 64, 128] {
                #[cfg(owned)]
                {
                    use ruvex_memory::words32::{Block, BlockStorage, Storage, Window};
                    use std::cell::RefCell;
                    thread_local! { static IDLE:RefCell<Window<64>>=const{RefCell::new(Window::new())}; }
                    struct Host;
                    impl BlockStorage for Host {
                        fn take(n: usize) -> Option<Block> {
                            IDLE.with_borrow_mut(|v| v.take(n))
                        }
                        fn recycle(b: Block) {
                            let _ = IDLE.try_with(|p| {
                                if let Ok(mut pool) = p.try_borrow_mut() {
                                    pool.recycle(b)
                                }
                            });
                        }
                    }
                    IDLE.with_borrow_mut(Window::clear);
                    run(
                        &mut (),
                        n,
                        live,
                        rolling,
                        |_, words| {
                            let mut v = Storage::acquire::<Host>(words.len()).unwrap();
                            v.write(words.len()).copy_from_slice(words);
                            (v, words.len())
                        },
                        |_, (v, n)| v.read()[*n - 1],
                        |_, v| drop(v),
                    );
                }
                #[cfg(adaptive)]
                run(
                    &mut ruvex_memory::AdaptivePool::<u32>::new(1 << 20),
                    n,
                    live,
                    rolling,
                    |p, s| {
                        let mut v = p.acquire(s.len()).unwrap();
                        v.as_mut_slice()[..s.len()].copy_from_slice(s);
                        (v, s.len())
                    },
                    |_, (v, len)| v.as_slice()[*len - 1],
                    |p, (v, _)| p.recycle(v),
                );
                #[cfg(any(small, thin, small_stream, thin_stream))]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| {
                        #[cfg(any(small, small_stream))]
                        let mut v = smallvec::SmallVec::<[u32; 4]>::new();
                        #[cfg(any(thin, thin_stream))]
                        let mut v = thin_vec::ThinVec::<u32>::new();
                        #[cfg(any(small, thin))]
                        v.extend_from_slice(s);
                        #[cfg(any(small_stream, thin_stream))]
                        for &x in s {
                            v.push(x)
                        }
                        v
                    },
                    |_, v| *v.last().unwrap(),
                    |_, v| drop(v),
                );
                #[cfg(any(inline_vec, paged_vec, fixed_vec))]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| {
                        use ruvex_sequence::Growable;
                        #[cfg(inline_vec)]
                        let mut v = ruvex_sequence::InlineVec::<u32, 4>::new(128);
                        #[cfg(fixed_vec)]
                        let mut v = ruvex_sequence::FixedVec::<u32, 128>::default();
                        #[cfg(paged_vec)]
                        let mut v = ruvex_sequence::PagedVec::<u32, 32>::new(128);
                        for &x in s {
                            v.try_push(x).unwrap()
                        }
                        (v, s.len())
                    },
                    |_, (v, len)| *ruvex_sequence::Sequence::at(v, *len - 1).unwrap(),
                    |_, v| drop(v),
                );
                #[cfg(standard)]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| s.to_vec(),
                    |_, v| *v.last().unwrap(),
                    |_, v| drop(v),
                );
                #[cfg(any(pages, retained))]
                ruvex_memory::with_pages::<u32, _>(1 << 20, 64, |p| {
                    #[cfg(retained)]
                    p.retain_empty(true);
                    run(
                        p,
                        n,
                        live,
                        rolling,
                        |p, s| {
                            let id = p.take(s.len()).unwrap();
                            p.get_mut(&id).copy_from_slice(s);
                            id
                        },
                        |p, id| *p.get(id).last().unwrap(),
                        |p, id| p.release(id),
                    );
                })
                .unwrap();
                #[cfg(buffers)]
                run(
                    &mut ruvex_memory::Buffers::new(1 << 20),
                    n,
                    live,
                    rolling,
                    |p, s| {
                        let mut v = p.take(s.len()).unwrap();
                        v.copy_reserved(s);
                        v
                    },
                    |_, v| *v.last().unwrap(),
                    |p, v| p.recycle(v),
                );
                #[cfg(handoff)]
                {
                    use ruvex_sequence::{Buffers, Direct, Inline, Limits, PooledVec, with_pool};
                    with_pool::<u32, Direct<u32>, _>(
                        Limits {
                            live_spills: 256,
                            max_len: 128,
                            payload_bytes: 1 << 20,
                            idle_slots: 256,
                            empty_descriptors: 0,
                        },
                        |p| {
                            let mut staging = Buffers::new(1 << 20);
                            run(
                                p,
                                n,
                                live,
                                rolling,
                                |p, s| {
                                    let mut v = PooledVec::new(&mut staging, 0, 128).unwrap();
                                    for &x in s {
                                        v.push(x).unwrap();
                                    }
                                    let out: Inline<u32, 4> = v.finish(p).unwrap();
                                    out
                                },
                                |_, v| *v.as_slice().last().unwrap(),
                                |p, v| v.recycle(p),
                            );
                        },
                    )
                    .unwrap();
                }
                #[cfg(any(shared_batch, shared_std))]
                {
                    let (limit, bytes) = black_box((128usize, 512usize));
                    #[cfg(shared_batch)]
                    let policy = ruvex_sequence::ReuseLimits::new(limit, bytes);
                    run(
                        &mut Vec::with_capacity(live + 1),
                        n,
                        live,
                        rolling,
                        |idle, s| {
                            #[cfg(shared_batch)]
                            let mut v = idle.pop().unwrap_or_else(ruvex_sequence::StdVec::new);
                            #[cfg(shared_std)]
                            let mut v = idle.pop().unwrap_or_else(Vec::new);
                            let mut it = s.iter();
                            #[cfg(shared_batch)]
                            policy
                                .try_writer(&mut v, s.len())
                                .unwrap()
                                .fill_with(|| *it.next().unwrap());
                            #[cfg(shared_std)]
                            {
                                let end = v.len().checked_add(s.len()).unwrap();
                                assert!(end <= limit);
                                v.try_reserve(s.len()).unwrap();
                                v.resize_with(end, || *it.next().unwrap());
                            }
                            v
                        },
                        |_, v| *v.last().unwrap(),
                        |idle, mut v| {
                            #[cfg(shared_batch)]
                            policy.reset(&mut v);
                            #[cfg(shared_std)]
                            if v.capacity() * 4 <= bytes {
                                v.clear()
                            } else {
                                v = Vec::new()
                            }
                            idle.push(v)
                        },
                    );
                }
                // Compare equal fallibility independently of the raw push control.
                #[cfg(fallible)]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| {
                        let mut v = Vec::new();
                        for &word in s {
                            if v.len() == v.capacity() {
                                v.try_reserve(1).unwrap();
                            }
                            v.push(word);
                        }
                        v
                    },
                    |_, v| *v.last().unwrap(),
                    |_, v| drop(v),
                );
                // Keep both policy words with the payload throughout the live set.
                #[cfg(any(checked, checked_batch))]
                run(
                    &mut Vec::with_capacity(live + 1),
                    n,
                    live,
                    rolling,
                    |idle, s| {
                        let mut owner = idle
                            .pop()
                            .unwrap_or_else(|| (Vec::new(), 128usize, 512usize));
                        let (v, limit) = (&mut owner.0, owner.1);
                        #[cfg(checked)]
                        for &word in s {
                            assert!(v.len() < limit);
                            if v.len() == v.capacity() {
                                v.try_reserve(1).unwrap();
                            }
                            v.push(word);
                        }
                        #[cfg(checked_batch)]
                        {
                            let end = v.len().checked_add(s.len()).unwrap();
                            assert!(end <= limit);
                            v.try_reserve(s.len()).unwrap();
                            let mut it = s.iter();
                            v.resize_with(end, || *it.next().unwrap());
                        }
                        owner
                    },
                    |_, (v, _, _)| *v.last().unwrap(),
                    |idle, mut owner| {
                        if owner.0.capacity() * 4 <= owner.2 {
                            owner.0.clear()
                        } else {
                            owner.0 = Vec::new()
                        }
                        idle.push(owner);
                    },
                );
                #[cfg(any(wrapped, transferred))]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| {
                        use ruvex_sequence::StdVec;
                        let mut v = StdVec::new();
                        for &word in s {
                            v.try_push(word).unwrap();
                        }
                        #[cfg(transferred)]
                        let v = v.into_vec();
                        v
                    },
                    |_, v| *v.last().unwrap(),
                    |_, v| drop(v),
                );
                #[cfg(any(reusable, reused_std, refill, refill_std, written))]
                {
                    #[cfg(any(reusable, refill, written))]
                    use ruvex_sequence::{Growable, ReusableVec};
                    run(
                        &mut Vec::with_capacity(live + 1),
                        n,
                        live,
                        rolling,
                        |idle, s| {
                            #[cfg(any(reusable, refill, written))]
                            let mut v = idle.pop().unwrap_or_else(|| ReusableVec::new(128, 512));
                            #[cfg(any(reused_std, refill_std))]
                            let mut v = idle.pop().unwrap_or_else(Vec::new);
                            #[cfg(written)]
                            {
                                use ruvex_sequence::Writable;
                                let mut it = s.iter();
                                v.try_writer(s.len())
                                    .unwrap()
                                    .fill_with(|| *it.next().unwrap());
                            }
                            #[cfg(refill)]
                            v.try_refill(s).unwrap();
                            #[cfg(refill_std)]
                            v.extend_from_slice(s);
                            #[cfg(any(reusable, reused_std))]
                            for &word in s {
                                #[cfg(reusable)]
                                v.try_push(word).unwrap();
                                #[cfg(reused_std)]
                                v.push(word);
                            }
                            v
                        },
                        |_, v| *v.last().unwrap(),
                        |idle, mut v| {
                            v.clear();
                            idle.push(v)
                        },
                    );
                }
                #[cfg(any(growing, padded))]
                run(
                    &mut (),
                    n,
                    live,
                    rolling,
                    |_, s| {
                        let mut v = Vec::new();
                        for &x in s {
                            v.push(x);
                        }
                        #[cfg(padded)]
                        let v = (v, s.len());
                        v
                    },
                    |_, v| {
                        #[cfg(padded)]
                        let v = &v.0;
                        *v.last().unwrap()
                    },
                    |_, v| drop(v),
                );
                #[cfg(any(previous, direct, builder, previous_builder))]
                {
                    use ruvex_sequence::{Direct, Limits, with_pool};
                    with_pool::<u32, Direct<u32>, _>(
                        Limits {
                            live_spills: 256,
                            max_len: 128,
                            payload_bytes: 1 << 20,
                            idle_slots: 256,
                            empty_descriptors: 0,
                        },
                        |p| {
                            run(
                                p,
                                n,
                                live,
                                rolling,
                                #[cfg(any(previous, direct))]
                                |p, s| ruvex_sequence::Inline::<u32, 4>::join(s, &[], p).unwrap(),
                                #[cfg(any(previous_builder, builder))]
                                |p, s| {
                                    ruvex_sequence::Builder::<u32, 4>::try_collect(
                                        p,
                                        s.iter().copied(),
                                    )
                                    .unwrap()
                                },
                                |_, v| *v.as_slice().last().unwrap(),
                                |p, v| v.recycle(p),
                            );
                        },
                    )
                    .unwrap();
                }
            }
        }
    }
}
