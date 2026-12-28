//! Sparse point operations only. Tree and hash controls omit length,
//! ordered enumeration and quota handling. They use the same cell codec.
use ruvex_kernel::{
    array::{Array, Limits},
    identity::with_domain,
    value::{Layout, Mixed, Scalar, Slot},
};
use std::{
    collections::{BTreeMap, HashMap},
    hint::black_box,
    num::NonZeroU64,
    time::Instant,
};

trait Points {
    fn write(&mut self, i: u32, x: f64);
    fn read(&self, i: u32) -> Option<f64>;
    fn remove(&mut self, i: u32) -> bool;
}
impl Points for Array<'_, Mixed> {
    fn write(&mut self, i: u32, x: f64) {
        self.set(i, Scalar::Number(x)).unwrap()
    }
    fn read(&self, i: u32) -> Option<f64> {
        self.get(i).unwrap().map(|v| match v {
            Scalar::Number(x) => x,
            _ => unreachable!(),
        })
    }
    fn remove(&mut self, i: u32) -> bool {
        self.delete(i).unwrap()
    }
}

type Cell<'d> = <Mixed as Layout<'d>>::Cell;
macro_rules! map_points {
    ($map:ident) => {
        impl<'d> Points for $map<u32, Cell<'d>> {
            fn write(&mut self, i: u32, x: f64) {
                let mut c = Cell::EMPTY;
                c.put_in(Scalar::Number(x), None).unwrap();
                self.insert(i, c);
            }
            fn read(&self, i: u32) -> Option<f64> {
                self.get(&i).map(|c| match c.read_in(None).unwrap() {
                    Scalar::Number(x) => x,
                    _ => unreachable!(),
                })
            }
            fn remove(&mut self, i: u32) -> bool {
                self.remove(&i).is_some()
            }
        }
    };
}
map_points!(BTreeMap);
map_points!(HashMap);

fn measure<P: Points>(mut new: impl FnMut() -> P, keys: &[u32]) {
    let mut rows: Vec<_> = (0..32768 / keys.len()).map(|_| new()).collect();
    let start = Instant::now();
    for row in &mut rows {
        for &k in keys {
            row.write(k, k as f64 + 0.25)
        }
    }
    let build = start.elapsed().as_nanos();
    let start = Instant::now();
    let mut check = 0u64;
    for row in black_box(&rows) {
        for &k in keys.iter().rev() {
            let value = row.read(k).unwrap();
            check = check.wrapping_mul(31).wrapping_add(value.to_bits() >> 16);
            assert!(row.read(k + 1).is_none());
        }
    }
    let read = start.elapsed().as_nanos();
    let start = Instant::now();
    for row in black_box(&mut rows) {
        for &k in keys.iter().step_by(2) {
            assert!(row.remove(k));
            row.write(k + 1, -(k as f64));
        }
    }
    let edit = start.elapsed().as_nanos();
    for row in &rows {
        for (i, &k) in keys.iter().enumerate() {
            if i % 2 == 0 {
                assert_eq!(row.read(k), None);
                assert_eq!(row.read(k + 1), Some(-(k as f64)));
            } else {
                assert_eq!(row.read(k), Some(k as f64 + 0.25));
                assert_eq!(row.read(k + 1), None);
            }
        }
    }
    println!("{} {build} {read} {edit} {check}", keys.len());
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut seed = args[0].parse::<u64>().unwrap();
    for width in [8, 64, 512, 4096] {
        let mut keys: Vec<u32> = (1..=width).map(|i| i * 65537).collect();
        match args[1].as_str() {
            "ascending" => (),
            "shuffle" => foundation_probe::shuffle(&mut keys, &mut seed),
            _ => panic!("expected ascending or shuffle"),
        }
        match args[2].as_str() {
            "array" => with_domain(NonZeroU64::MIN, |d| {
                measure(
                    || {
                        Array::<Mixed>::new(
                            d,
                            Limits {
                                dense: 0,
                                sparse: width,
                                escapes: 0,
                            },
                        )
                        .unwrap()
                    },
                    &keys,
                )
            }),
            "tree" => measure(BTreeMap::<u32, Cell>::new, &keys),
            "hash" => measure(HashMap::<u32, Cell>::new, &keys),
            _ => panic!("expected array, tree or hash"),
        }
    }
}
