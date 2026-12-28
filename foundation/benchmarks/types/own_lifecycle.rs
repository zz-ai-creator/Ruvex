//! Costs excluded from steady-state access_sites timing. Times are batch ns.
use ruvex_kernel::{
    identity::with_domain,
    object::{Key, Limits, direct, plain},
    value::{Mixed, Scalar},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const ROWS: usize = 128;
const SCANS: usize = 32;
fn sample(width: usize, trial: usize, direct_first: bool) {
    with_domain(NonZeroU64::MIN, |d| {
        let mut atoms = d.heap(width as u32).unwrap();
        let keys: Vec<_> = (0..width)
            .map(|i| Key::atom(atoms.insert(i).unwrap()))
            .collect();
        let limits = Limits {
            objects: ROWS as u32,
            properties: (ROWS * width) as u32,
            shapes: 0,
            shape_keys: width as u32,
            escapes: 0,
        };
        let key = keys[(width - 1) / 2];
        let flags = direct::Attributes {
            enumerable: false,
            ..Default::default()
        };
        let mut previous = None;
        // Both implementations run the same loops with static dispatch.
        macro_rules! measure {
            ($name:literal,$make:expr,$store:ident,$id:ident,$entries:expr,$update:expr,$count:expr)=>{
                let mut $store=$make.unwrap();
                let ids:[_;ROWS]=std::array::from_fn(|_|$store.create().unwrap());
                let start=Instant::now();
                for &id in black_box(&ids){
                    for (i,&k) in keys.iter().enumerate(){
                        $store.set(id,k,Scalar::Number(i as f64+0.5)).unwrap();
                    }
                }
                let grow=start.elapsed().as_nanos();
                let bytes=$store.retained_bytes();
                let start=Instant::now();
                for &id in &ids{
                    assert!($store.delete(id,key).unwrap());
                    $store.set(id,key,Scalar::Number(-0.5)).unwrap();
                }
                let edit=start.elapsed().as_nanos();
                let edited=$store.retained_bytes();
                let start=Instant::now();
                let mut hash=0u64;
                for _ in 0..SCANS{
                    for &$id in black_box(&ids){
                        for entry in $entries{
                            let(k,Scalar::Number(n))=entry.unwrap() else {panic!("numeric field")};
                            hash=hash.wrapping_mul(31).wrapping_add((n.to_bits()>>24)^(*k.atom_value(&atoms).unwrap() as u64));
                        }
                    }
                }
                let scan=start.elapsed().as_nanos();
                if let Some(expected)=previous.replace(hash){assert_eq!(hash,expected);}
                let start=Instant::now();
                for &$id in &ids{$update.unwrap();}
                let change=start.elapsed().as_nanos();
                let flagged=$store.retained_bytes();
                for &$id in &ids{assert_eq!($count,width-1);}
                if trial>0{
                    println!("{trial},{},{width},{grow},{edit},{scan},{change},{bytes},{edited},{flagged},{hash}",$name);
                }
            }
        }
        for use_direct in [direct_first, !direct_first] {
            if use_direct {
                measure!(
                    "direct",
                    direct::Objects::<Mixed, 2>::new(d, limits),
                    o,
                    id,
                    o.fields(id).unwrap().entries(),
                    o.edit(id).unwrap().set_attributes(key, flags),
                    o.fields(id).unwrap().enumerable_keys().count()
                );
            } else {
                measure!(
                    "plain",
                    plain::Objects::<Mixed>::new(d, limits),
                    o,
                    id,
                    o.entries(id).unwrap(),
                    o.set_attributes(id, key, flags),
                    o.enumerable_names(id).unwrap().count()
                );
            }
        }
    });
}
fn main() {
    println!("trial,arm,width,grow_ns,edit_ns,scan_ns,flags_ns,grown,edited,flagged,digest");
    for trial in 0..=32 {
        for width in [2, 16, 127] {
            sample(width, trial, trial % 2 == 0);
        }
    }
}
