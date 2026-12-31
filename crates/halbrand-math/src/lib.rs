//! The numbers that several parts of Halbrand need. Every function gives the same result on every
//! machine.

mod beta;
pub mod logistic;
mod numbers;
mod random;

pub use beta::{beta_quantile, t_critical_squared, t_two_sided};
pub use numbers::{deviation, dot, largest, mean, median, quantile, sum, Matrix, TIE};
pub use random::{mix, Rng};
