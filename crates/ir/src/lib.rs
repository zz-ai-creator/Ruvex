//! Virtual names and physical destinations for tree expression regions.
//! A join reuses one destination across disjoint arms.
#![no_std]
use ruvex_source::Span;

#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub register: u8,
    pub origin: Span,
}

#[derive(Debug, Default)]
pub struct Region {
    high_water: u16,
}

impl Region {
    pub fn name(&mut self, depth: u16, origin: Span) -> Option<Place> {
        let register = u8::try_from(depth).ok()?;
        self.high_water = self.high_water.max(depth + 1);
        Some(Place { register, origin })
    }
    pub fn width(&self) -> u16 {
        self.high_water
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn branches_reuse_names() {
        let mut r = Region::default();
        let span = Span::new(0, 1).unwrap();
        for n in [0, 1, 2, 1, 2, 0] {
            assert_eq!(u16::from(r.name(n, span).unwrap().register), n);
        }
        assert_eq!(r.width(), 3);
        assert!(r.name(256, span).is_none());
    }
}
