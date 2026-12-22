//! Runs a slow, blocking piece of the engine on a thread of its own and brings
//! its progress and its result back as iced messages.

use iced::Task;
use iced::futures::channel::mpsc::{self, UnboundedSender};
use std::thread;

#[derive(Debug, Clone, PartialEq)]
pub enum Event<P, T> {
    Progress(P),
    Done(T),
}

/// Sends the progress of a piece of work. A window that no longer listens
/// changes nothing for the work.
pub struct Progress<P, T>(UnboundedSender<Event<P, T>>);

impl<P, T> Progress<P, T> {
    pub fn send(&self, progress: P) {
        let _ = self.0.unbounded_send(Event::Progress(progress));
    }
}

/// Starts `work` at once. To stop it, keep a clone of the
/// [`Cancel`](crate::engine::restic::Cancel) it was given.
pub fn run<P, T>(work: impl FnOnce(&Progress<P, T>) -> T + Send + 'static) -> Task<Event<P, T>>
where
    P: Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = mpsc::unbounded();
    thread::spawn(move || {
        let progress = Progress(sender);
        let result = work(&progress);
        let _ = progress.0.unbounded_send(Event::Done(result));
    });
    Task::stream(receiver)
}

/// [`run`] for a piece of work that has nothing to say before its end.
pub fn once<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    run(|_: &Progress<(), T>| work()).then(|event| match event {
        Event::Done(result) => Task::done(result),
        Event::Progress(()) => Task::none(),
    })
}
