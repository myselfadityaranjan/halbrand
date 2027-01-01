//! The numbers that several parts of Halbrand need. Every function gives the same result on every
//! machine.

#![warn(missing_docs, unnameable_types)]

pub mod logistic;
mod numbers;
mod random;
mod speed;

pub use numbers::{deviation, dot, largest, mean, median, quantile, sum, Matrix, TIE};
pub use random::{mix, Rng};
pub use speed::assert_no_square;
