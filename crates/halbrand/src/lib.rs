//! Find out whether a comparison between AI agents is about the agents or about the harness they
//! ran in.
//!
//! A [`Study`] is a folder with the recorded runs of some agents on shared tasks.

pub mod demo;
mod study;

pub use study::Study;
