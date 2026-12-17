//! Immutable trace with two bounded outgoing links. Counts work units,
//! not bytes or a real collector pause. No concurrent mutation is modeled.
use alloc::{vec, vec::Vec};
pub struct Graph(Vec<[usize; 2]>);
impl Graph {
    pub fn ring(n: usize) -> Self {
        assert!(n >= 2);
        let live = n * 3 / 4;
        Self(
            (0..n)
                .map(|i| [(i + 1) % live, (i * 43 + 3) % live])
                .collect(),
        )
    }
    pub fn mark(&self, quantum: usize, passes: usize) -> u64 {
        assert_ne!(quantum, 0);
        let mut gray = Vec::with_capacity(self.0.len());
        let mut visited = vec![false; self.0.len()];
        let mut digest = 0u64;
        for root in 0..passes {
            visited.fill(false);
            let root = root % self.0.len();
            gray.push(root);
            visited[root] = true;
            while !gray.is_empty() {
                for _ in 0..quantum {
                    let Some(i) = gray.pop() else { break };
                    for &child in &self.0[i] {
                        if !visited[child] {
                            visited[child] = true;
                            gray.push(child);
                        }
                    }
                    digest = digest.rotate_left(5) ^ (i as u64);
                }
                core::hint::black_box(gray.len());
            }
        }
        digest
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn cuts_preserve_work() {
        let g = super::Graph::ring(256);
        let digest = g.mark(1, 260);
        assert_eq!(digest, g.mark(7, 260));
        assert_eq!(digest, g.mark(usize::MAX, 260));
    }
}
