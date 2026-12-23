//! The split of labelled examples into the ones a model is fitted from and the ones it is
//! checked on. Every Edge tool holds out examples in the same way, so their checks can be compared.

use sha2::{Digest, Sha256};

/// How examples are held out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holdout {
    /// The share of the examples to hold out, in percent. Taken as 1 to 50: the model is fitted
    /// from at least half.
    pub percent: u8,
    /// Which examples are drawn: the same seed always draws the same ones, another seed others.
    pub seed: u64,
}

impl Default for Holdout {
    /// One example in five.
    fn default() -> Self {
        Self {
            percent: 20,
            seed: 0,
        }
    }
}

/// Which examples fit the model and which check it, by index, both in rising order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    /// The examples the model is fitted from.
    pub fitted: Vec<usize>,
    /// The examples held out, to ask the model about.
    pub held: Vec<usize>,
}

impl Holdout {
    fn share(&self) -> usize {
        usize::from(self.percent.clamp(1, 50))
    }

    /// The fewest examples that can be split: with fewer, the share is less than one example.
    #[must_use]
    pub fn least(&self) -> usize {
        100_usize.div_ceil(self.share())
    }

    /// Splits `count` examples, or gives `None` when there are fewer than [`Holdout::least`]. The
    /// draw depends on the count and the settings only, and on every machine it is the same: the
    /// examples are ranked by the SHA-256 hash of the seed and their index.
    #[must_use]
    pub fn split(&self, count: usize) -> Option<Split> {
        if count < self.least() {
            return None;
        }
        let mut ranked: Vec<usize> = (0..count).collect();
        ranked.sort_by_cached_key(|&index| {
            let mut hash = Sha256::new();
            hash.update(self.seed.to_le_bytes());
            hash.update((index as u64).to_le_bytes());
            hash.finalize().to_vec()
        });
        let mut fitted = ranked.split_off(count * self.share() / 100);
        let mut held = ranked;
        held.sort_unstable();
        fitted.sort_unstable();
        Some(Split { fitted, held })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_is_held_out_and_every_example_is_on_one_side() -> Result<(), &'static str> {
        for (percent, count, held) in [(20, 5, 1), (20, 11, 2), (50, 2, 1), (10, 30, 3)] {
            let split = Holdout { percent, seed: 7 }.split(count).ok_or("a split")?;
            assert_eq!(split.held.len(), held);
            let mut all = [split.held, split.fitted].concat();
            all.sort_unstable();
            assert_eq!(all, (0..count).collect::<Vec<_>>());
        }
        Ok(())
    }

    #[test]
    fn too_few_examples_are_not_split() {
        assert_eq!(Holdout::default().least(), 5);
        assert_eq!(Holdout::default().split(4), None);
        let third = Holdout {
            percent: 30,
            seed: 0,
        };
        assert_eq!(third.least(), 4);
        assert_eq!(third.split(3), None);
        // A share over a half is taken as a half, and none as one percent.
        let all = Holdout {
            percent: 100,
            seed: 0,
        };
        assert_eq!(all.split(10).map(|split| split.held.len()), Some(5));
        let none = Holdout {
            percent: 0,
            seed: 0,
        };
        assert_eq!(none.least(), 100);
    }

    #[test]
    fn a_seed_always_draws_the_same_examples_and_another_seed_draws_others() {
        let draw = |seed| Holdout { percent: 20, seed }.split(50);
        assert_eq!(draw(1), draw(1));
        assert_ne!(draw(1), draw(2));
        // The draw is part of what a check means, so it may not change with a new version. The
        // number was worked out with Python's hashlib.
        assert_eq!(
            Holdout::default().split(5).map(|split| split.held),
            Some(vec![0])
        );
    }
}
