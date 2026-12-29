//! How far a task on another thread is.

use std::sync::{Arc, Mutex, PoisonError};

/// Shared by a task, which sets it, and the interface, which shows it.
#[derive(Clone, Default)]
pub struct Progress(Arc<Mutex<Step>>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// What it does now; empty when there is nothing to say.
    pub text: String,
    /// The part that is done, from 0 to 1; none when nobody knows.
    pub done: Option<f32>,
}

impl Progress {
    pub fn set(&self, text: impl Into<String>, done: Option<f32>) {
        let done = done.map(|done| done.clamp(0.0, 1.0));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Step { text: text.into(), done };
    }

    pub fn step(&self) -> Step {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The part that some bytes are of a total.
pub fn part(bytes: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (bytes as f64 / total as f64) as f32)
}
