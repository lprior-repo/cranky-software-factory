//! SplitMix64. One seed fixes the whole run.

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let a = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let b = (a ^ (a >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        b ^ (b >> 31)
    }

    /// Uniform enough for testing. Returns 0 when `bound` is 0.
    pub fn below(&mut self, bound: u64) -> u64 {
        self.next_u64().checked_rem(bound).unwrap_or(0)
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    /// An amount biased towards the edges: 0, 1, `near` and its neighbours, `u64::MAX`.
    pub fn edge(&mut self, near: u64) -> u64 {
        match self.below(9) {
            0 => 0,
            1 => 1,
            2 => near,
            3 => near.saturating_add(1),
            4 => near.saturating_sub(1),
            5 => u64::MAX,
            6 => u64::MAX.saturating_sub(self.below(4)),
            _ => self.below(near.saturating_add(2)),
        }
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        let index = self.below(items.len() as u64);
        usize::try_from(index).ok().and_then(|i| items.get(i))
    }
}
