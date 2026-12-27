use core::num::NonZeroU64;
use inline_storage::{Buffers, PooledVec};
use ruvex_kernel::{
    array::{self, Array},
    identity::{Domain, with_domain},
    object::{self, Key, Objects},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_text::{
    View,
    pooled::{Budget, with_pool},
};

fn consume<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut scratch = Buffers::<u16>::new(4096);
    let mut names = d.heap(32).unwrap();
    let mut a = Array::<L>::new(
        d,
        array::Limits {
            dense: 64,
            sparse: 2,
            escapes: 0,
        },
    )
    .unwrap();
    let mut o = Objects::<L>::new(
        d,
        object::Limits {
            objects: 2,
            shapes: 100,
            shape_keys: 1024,
            properties: 64,
            escapes: 0,
        },
    )
    .unwrap();
    let id = o.create().unwrap();
    let mut keys = Vec::new();
    let input = core::array::from_fn::<_, 32, _>(|i| if i == 17 { 0xd800u16 } else { i as u16 });
    with_pool(
        Budget {
            max_len: 128,
            latin1_bytes: 128,
            utf16_bytes: 256,
            live_per_width: 2,
            idle_per_width: 2,
        },
        |mut pool| {
            let mut v = PooledVec::new(&mut scratch, 0, 32).unwrap();
            for u in input {
                v.push(u).unwrap();
            }
            let t = pool.copy(View::Utf16(&v)).unwrap();
            for &u in v.iter() {
                let key = Key::atom(names.insert(u).unwrap());
                keys.push(key);
                let n = Scalar::Number(f64::from(u));
                a.push(n).unwrap();
                o.set(id, key, n).unwrap();
            }
            drop(v);
            let mut next = PooledVec::new(&mut scratch, 32, 32).unwrap();
            for _ in 0..32 {
                next.push(0xffff).unwrap();
            }
            for (i, &u) in input.iter().enumerate() {
                assert_eq!(t.get(i), Some(u));
                let n = Some(Scalar::Number(f64::from(u)));
                assert_eq!(a.get(i as u32).unwrap(), n);
                assert_eq!(o.get(id, keys[i]).unwrap(), n);
            }
            pool.recycle(t);
        },
    )
    .unwrap();
}
#[test]
fn independent_results_survive_scratch_reuse() {
    with_domain(NonZeroU64::MIN, |d| {
        consume::<Wide>(d);
        consume::<Mixed>(d);
        consume::<Packed>(d);
    })
}
