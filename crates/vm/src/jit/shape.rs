//! Task-local shape transitions for small ordinary data records.
//! Replaying the live descriptors handles deletion and redefinition without
//! keeping any receiver alive. An ID is never recycled within a task.
use super::*;
const MAX_EDGES: usize = 512;
#[derive(Default)]
pub(super) struct Shapes {
    edges: BTreeMap<(u16, [u16; 16], u8, u8), u16>,
}
impl Shapes {
    pub(super) fn identify(&mut self, heap: &Heap, h: Handle, frozen: bool) -> Option<u16> {
        let mut id = 0;
        heap.visit_data_layout(h, |name, attrs| {
            let flags = u8::from(attrs.writable)
                | (u8::from(attrs.enumerable) << 1)
                | (u8::from(attrs.configurable) << 2);
            let mut key = [0; 16];
            key[..name.len()].copy_from_slice(name);
            let edge = (id, key, name.len() as u8, flags);
            if let Some(&next) = self.edges.get(&edge) {
                id = next;
                return true;
            }
            if frozen || self.edges.len() >= MAX_EDGES {
                return false;
            }
            id = 1 + self.edges.len() as u16;
            self.edges.insert(edge, id);
            true
        })
        .then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_layout_transitions() {
        let mut heap = Heap::new(65536);
        let a = heap.object().unwrap();
        let b = heap.object().unwrap();
        let mut shapes = Shapes::default();
        for h in [a, b] {
            heap.define_initial(
                h,
                alloc::vec![97],
                ruvex_heap::Data::ordinary(Value::Number(1.)),
            )
            .unwrap();
        }
        let one = shapes.identify(&heap, a, false).unwrap();
        assert_eq!(Some(one), shapes.identify(&heap, b, true));
        heap.define_initial(
            a,
            alloc::vec![98],
            ruvex_heap::Data::ordinary(Value::Number(2.)),
        )
        .unwrap();
        assert_eq!(None, shapes.identify(&heap, a, true));
        assert_ne!(Some(one), shapes.identify(&heap, a, false));
        assert_eq!(Some(one), shapes.identify(&heap, b, false));
    }
}
