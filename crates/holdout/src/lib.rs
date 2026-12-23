//! The split of labelled examples into the ones a model is fitted from and the ones it is
//! checked on. Every Edge tool holds out the same examples, so their checks can be compared.

/// One example of this many is held out, and fewer examples than this are not split.
const ONE_IN: usize = 5;

/// Which examples fit the model and which check it, by index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    /// The examples the model is fitted from.
    pub fitted: Vec<usize>,
    /// The examples held out, to ask the model about.
    pub held: Vec<usize>,
}

/// Holds out every fifth of `count` examples, always the same ones. `None` with fewer than five,
/// since there is nothing to hold out.
#[must_use]
pub fn split(count: usize) -> Option<Split> {
    if count < ONE_IN {
        return None;
    }
    let (held, fitted) = (0..count).partition(|index| index % ONE_IN == ONE_IN - 1);
    Some(Split { fitted, held })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fifth_example_is_held_out_and_four_are_not_split() {
        assert_eq!(split(4), None);
        assert_eq!(
            split(5),
            Some(Split {
                fitted: vec![0, 1, 2, 3],
                held: vec![4],
            })
        );
        assert_eq!(
            split(11),
            Some(Split {
                fitted: vec![0, 1, 2, 3, 5, 6, 7, 8, 10],
                held: vec![4, 9],
            })
        );
    }
}
