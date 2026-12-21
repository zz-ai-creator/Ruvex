//! View-to-view movement within one paid interpreter step. No guest call,
//! arena allocation or collection can run while the ranges are borrowed.
use super::*;
use core::ops::Range;

struct Region {
    buffer: Handle,
    kind: Element,
    bytes: Range<usize>,
}

impl Heap {
    fn region(
        &self,
        h: Handle,
        start: usize,
        count: usize,
    ) -> Result<Option<Region>, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Ok(None);
        };
        let layout = &v[0];
        let Some(kind) = layout.indexed else {
            return Ok(None);
        };
        let block = self.block(layout.buffer)?.ok_or(StorageError::Kind)?;
        let Ok(range) = layout.view.range(block) else {
            return Ok(None);
        };
        let width = kind.size();
        let len = range.len() / width;
        if start > len || count > len - start {
            return Ok(None);
        }
        let pos = range.start + start * width;
        Ok(Some(Region {
            buffer: layout.buffer,
            kind,
            bytes: pos..pos + count * width,
        }))
    }

    /// Copy one caller-bounded chunk. Validate both live views before writing.
    /// Overlapping conversions of multiple elements require an earlier
    /// snapshot by the caller. Return false before writing in that case.
    pub fn copy_elements(
        &mut self,
        source: Handle,
        target: Handle,
        from: usize,
        to: usize,
        count: usize,
    ) -> Result<bool, StorageError> {
        let Some(src) = self.region(source, from, count)? else {
            return Ok(false);
        };
        let Some(dst) = self.region(target, to, count)? else {
            return Ok(false);
        };
        if src.kind.bigint() != dst.kind.bigint() {
            return Ok(false);
        }
        if count == 0 {
            return Ok(true);
        }
        // Same-type copies preserve the raw encoding, including NaN payloads.
        // Both BigInt representations wrap modulo 2^64.
        if src.kind == dst.kind || src.kind.bigint() {
            self.copy_buffer_range(
                src.buffer,
                src.bytes.start,
                dst.buffer,
                dst.bytes.start,
                src.bytes.len(),
            )?;
            return Ok(true);
        }
        let (input, output) = if src.buffer != dst.buffer {
            let (a, b) = self.buffer_pair(src.buffer, dst.buffer)?;
            (&a[src.bytes], &mut b[dst.bytes])
        } else {
            let bytes = self.buffer_bytes_mut(src.buffer)?;
            if src.bytes.end <= dst.bytes.start {
                let (a, b) = bytes.split_at_mut(dst.bytes.start);
                (&a[src.bytes], &mut b[..dst.bytes.len()])
            } else if dst.bytes.end <= src.bytes.start {
                let (a, b) = bytes.split_at_mut(src.bytes.start);
                (&b[..src.bytes.len()], &mut a[dst.bytes])
            } else if count == 1 {
                // A species constructor may select an overlapping view.
                let mut scratch = [0u8; 8];
                scratch[..src.bytes.len()].copy_from_slice(&bytes[src.bytes]);
                convert(
                    src.kind,
                    dst.kind,
                    &scratch[..src.kind.size()],
                    &mut bytes[dst.bytes],
                )?;
                return Ok(true);
            } else {
                return Ok(false);
            }
        };
        convert(src.kind, dst.kind, input, output)?;
        Ok(true)
    }
}

fn convert(
    input: Element,
    output: Element,
    from: &[u8],
    to: &mut [u8],
) -> Result<(), StorageError> {
    for (a, b) in from
        .chunks_exact(input.size())
        .zip(to.chunks_exact_mut(output.size()))
    {
        let mut bits = [0; 8];
        bits[..a.len()].copy_from_slice(a);
        let value = input.decode(u64::from_le_bytes(bits));
        b.copy_from_slice(&output.bits(value)?.to_le_bytes()[..output.size()]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_matches_individual_conversions_and_keeps_guards() {
        for input in Element::ALL {
            for output in Element::ALL {
                let mut heap = Heap::new(1 << 18);
                let p = heap.object().unwrap();
                let s = heap.byte_buffer(p, 256, None).unwrap();
                let d = heap.byte_buffer(p, 256, None).unwrap();
                let e = heap.byte_buffer(p, 256, None).unwrap();
                for (i, b) in heap.buffer_bytes_mut(s).unwrap().iter_mut().enumerate() {
                    *b = (i * 31 + 145) as u8;
                }
                for h in [d, e] {
                    heap.buffer_bytes_mut(h).unwrap().fill(0x5a);
                }
                let a = heap.indexed_view(p, s, 8, Some(26), input).unwrap();
                let b = heap.indexed_view(p, d, 16, Some(27), output).unwrap();
                let c = heap.indexed_view(p, e, 16, Some(27), output).unwrap();
                let before = heap.used();
                let copied = heap.copy_elements(a, b, 2, 3, 23).unwrap();
                assert_eq!(copied, input.bigint() == output.bigint());
                if copied {
                    if input == output {
                        let width = input.size();
                        heap.copy_buffer_range(s, 8 + 2 * width, e, 16 + 3 * width, 23 * width)
                            .unwrap();
                    } else {
                        for i in 0..23 {
                            let v = heap.indexed_value(a, 2 + i).unwrap().unwrap();
                            assert!(heap.write_indexed(c, 3 + i, v).unwrap());
                        }
                    }
                }
                assert_eq!(heap.used(), before);
                assert_eq!(
                    heap.block(d).unwrap().unwrap().bytes().unwrap(),
                    heap.block(e).unwrap().unwrap().bytes().unwrap(),
                    "{input:?} to {output:?}"
                );
            }
        }
    }

    #[test]
    fn chunks_recheck_both_ranges_and_refuse_unsafe_aliases() {
        let mut heap = Heap::new(1 << 18);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 16, Some(32)).unwrap();
        let a = heap.indexed_view(p, b, 0, None, Element::Uint8).unwrap();
        let w = heap
            .indexed_view(p, b, 0, Some(4), Element::Uint32)
            .unwrap();
        heap.buffer_bytes_mut(b).unwrap().fill(42);
        for (from, to, count) in [(0, 0, 2), (0, 2, 3), (usize::MAX, 0, 1), (0, 0, usize::MAX)] {
            assert!(!heap.copy_elements(a, w, from, to, count).unwrap());
        }
        assert_eq!(heap.block(b).unwrap().unwrap().bytes().unwrap(), &[42; 16]);
        assert!(heap.copy_elements(a, w, 0, 0, 1).unwrap());
        assert_eq!(heap.indexed_number(w, 0).unwrap(), Some(42.));
        heap.resize_buffer(b, 8).unwrap();
        assert!(!heap.copy_elements(a, w, 0, 0, 1).unwrap());
        heap.resize_buffer(b, 16).unwrap();
        assert!(heap.copy_elements(w, a, 0, 0, 1).unwrap());
        heap.detach_buffer(b).unwrap();
        assert!(!heap.copy_elements(w, a, 0, 0, 1).unwrap());
    }
}
