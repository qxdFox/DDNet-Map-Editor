/// The random numbers of DDNet's server (PCG-XSH-RR), which pick one of several teleporter exits
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prng {
    state: u64,
    increment: u64,
}

/// The same numbers every time, for what does not matter
impl Default for Prng {
    fn default() -> Self {
        Self::new([0; 2])
    }
}

impl Prng {
    pub fn new(seed: [u64; 2]) -> Self {
        let increment = (seed[1] << 1) | 1;
        let state = seed[0].wrapping_add(increment);
        let mut new = Self { state, increment };
        new.bits();
        new
    }

    pub fn bits(&mut self) -> u32 {
        let x = self.state;
        self.state = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(self.increment);
        (((x ^ (x >> 18)) >> 27) as u32).rotate_right((x >> 59) as u32)
    }

    /// A number below the given one, or 0 without using up a random number if there is no choice
    pub fn below(&mut self, count: usize) -> usize {
        if count <= 1 {
            0
        } else {
            self.bits() as usize % count
        }
    }
}
