use core::num::NonZeroU64;
use ruvex_kernel::{
    array::{self, Array},
    identity::{Domain, with_domain},
    object::{self, Key, Objects},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_sequence::{Buffers, Growable, InlineVec, PagedVec, PooledVec, Sequence};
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
    let mut keys = PagedVec::<_, 8>::new(32);
    let mut col = Column::<L>::new(d, 33, 0, 2).unwrap();
    let payload = 0xfffa_0000_0000_0001;
    col.set(32, Scalar::Number(f64::from_bits(payload)))
        .unwrap();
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
            let mut staged = InlineVec::<_, 8>::new(32);
            for &u in &*v {
                staged.try_push(u).unwrap();
            }
            let frozen = staged.freeze().unwrap();
            let t = pool.copy(View::Utf16(frozen.as_slice())).unwrap();
            drop(frozen);
            for (i, &u) in v.iter().enumerate() {
                let key = Key::atom(names.insert(u).unwrap());
                keys.try_push(key).unwrap();
                let n = Scalar::Number(f64::from(u));
                a.push(n).unwrap();
                col.set(i, n).unwrap();
                o.set(id, key, n).unwrap();
            }
            drop(v);
            let mut next = PooledVec::new(&mut scratch, 32, 32).unwrap();
            for _ in 0..32 {
                next.push(0xffff).unwrap();
            }
            let mut decoded = [Scalar::Undefined; 33];
            assert!(col.read_into(usize::MAX, &mut decoded).is_err());
            assert!(col.read_into(1, &mut decoded).is_err());
            assert_eq!(decoded, [Scalar::Undefined; 33]);
            col.read_into(0, &mut decoded).unwrap();
            let Scalar::Number(x) = decoded[32] else {
                panic!()
            };
            assert_eq!(x.to_bits(), payload);
            for (i, &u) in input.iter().enumerate() {
                assert_eq!(t.get(i), Some(u));
                let n = Some(Scalar::Number(f64::from(u)));
                assert_eq!(a.get(i as u32).unwrap(), n);
                assert_eq!(o.get(id, *keys.at(i).unwrap()).unwrap(), n);
                assert_eq!(Some(decoded[i]), n);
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
