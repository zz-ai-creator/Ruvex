//! Sparse array length is independent of physical element storage. No
//! conversion or guest callbacks take place during descending deletion.
use super::{Attributes, Data, Properties};

pub const LENGTH: &[u16] = &[108, 101, 110, 103, 116, 104];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resize {
    More,
    Complete(bool),
}

impl<V> Properties<V> {
    pub fn array() -> Self {
        Self {
            length_writable: Some(true),
            ..Self::default()
        }
    }
    pub fn length(&self) -> Option<Data<u32>> {
        Some(Data {
            value: self.length,
            attributes: Attributes {
                writable: self.length_writable?,
                enumerable: false,
                configurable: false,
            },
        })
    }
    /// Length follows every index, preceding every ordinary name.
    pub fn length_position(&self) -> Option<usize> {
        self.length_writable?;
        Some(self.entries.partition_point(|e| e.index.is_some()))
    }
    /// One step per occupied element, followed by a completion check.
    /// Caller retains the request and exclusive access until completion.
    pub fn resize_step(&mut self, target: u32, writable: bool) -> Resize {
        match self.length_writable {
            None => return Resize::Complete(false),
            Some(false) => return Resize::Complete(target == self.length && !writable),
            Some(true) => {}
        }
        if target < self.length {
            let end = self.entries.partition_point(|e| e.index.is_some());
            if let Some(i) = end.checked_sub(1) {
                let field = &self.entries[i];
                let index = field.index.expect("index prefix");
                if index >= target {
                    if !field.data.attributes.configurable {
                        self.length = index + 1;
                        self.length_writable = Some(writable);
                        return Resize::Complete(false);
                    }
                    self.remove(i);
                    self.length = index;
                    return Resize::More;
                }
            }
        }
        self.length = target;
        self.length_writable = Some(writable);
        Resize::Complete(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    fn put(p: &mut Properties<i32>, name: &str, fixed: bool) -> bool {
        let mut item = Data::ordinary(42);
        item.attributes.configurable = !fixed;
        p.define(name.encode_utf16().collect(), item, |a, b| a == b)
            .unwrap()
    }
    #[test]
    fn sparse_growth_holes_and_order() {
        let mut a = Properties::array();
        for k in ["tag", "-0", "4294967295", "3", "01", "4294967294"] {
            assert!(put(&mut a, k, false));
        }
        assert_eq!(a.length().unwrap().value, u32::MAX);
        assert_eq!(a.length_position(), Some(2));
        assert!(
            a.keys().eq(
                ["3", "4294967294", "length", "tag", "-0", "4294967295", "01"]
                    .iter()
                    .map(|s| s.encode_utf16().collect::<Vec<_>>())
            )
        );
        assert!(!put(&mut a, "length", false));
        assert!(!a.delete(LENGTH));
        assert!(a.delete(&[51]));
        assert_eq!(a.length().unwrap().value, u32::MAX);
        assert_eq!(a.resize_step(10, true), Resize::More);
        assert_eq!(a.resize_step(10, true), Resize::Complete(true));
        assert_eq!(a.length_position(), Some(0));
        assert_eq!(a.length().unwrap().value, 10);
        a.prevent_extensions();
        assert!(!put(&mut a, "20", false));
        assert_eq!(a.length().unwrap().value, 10);
        assert_eq!(a.resize_step(40, true), Resize::Complete(true));
        assert_eq!(a.length().unwrap().value, 40);
    }
    #[test]
    fn shrink_failure_commits_deletions_above_blocker_then_locks() {
        let mut a = Properties::array();
        for k in ["9", "2", "12", "20", "key"] {
            assert!(put(&mut a, k, k == "9"))
        }
        assert_eq!(a.resize_step(0, false), Resize::More);
        assert_eq!(a.resize_step(0, false), Resize::More);
        assert_eq!(a.resize_step(0, false), Resize::Complete(false));
        let d = a.length().unwrap();
        assert_eq!(d.value, 10);
        assert!(!d.attributes.writable && !d.attributes.configurable && !d.attributes.enumerable);
        assert_eq!(a.length_position(), Some(2));
        assert_eq!(a.resize_step(10, false), Resize::Complete(true));
        assert_eq!(a.resize_step(10, true), Resize::Complete(false));
        assert!(put(&mut a, "5", false));
        assert!(!put(&mut a, "10", false));
        assert!(!a.delete(&[57]));
        assert!(a.delete(&[50]));
        assert_eq!(a.length().unwrap().value, 10);
    }
}
