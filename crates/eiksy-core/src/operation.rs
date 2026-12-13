//! Cooperative background-operation primitives shared by every UI adapter.
//!
//! Cancellation is cooperative: blocking I/O must use finite timeouts and
//! check the token between calls. Dropping a handle requests cancellation but
//! never pretends to interrupt an arbitrary blocking system call.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
};

#[derive(Clone, Debug, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A deliberately non-sensitive failure identifier. Adapters map it to UI text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationFailure {
    Failed,
    InvalidInput,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationEvent<T> {
    Started,
    Progress(T),
    Completed,
    Cancelled,
    Failed(OperationFailure),
}

pub struct OperationHandle<T> {
    cancellation: CancellationToken,
    events: Receiver<OperationEvent<T>>,
    worker: Option<JoinHandle<()>>,
}

impl<T> OperationHandle<T> {
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    pub fn events(&self) -> &Receiver<OperationEvent<T>> {
        &self.events
    }

    /// Wait for the worker to finish. The worker must cooperate with cancellation.
    pub fn join(mut self) -> thread::Result<()> {
        self.worker.take().map_or(Ok(()), JoinHandle::join)
    }
}

impl<T> Drop for OperationHandle<T> {
    fn drop(&mut self) {
        self.cancellation.cancel();
        // Detach rather than block a UI thread during destruction. The worker
        // owns its resources and exits when its next cancellation check runs.
        self.worker.take();
    }
}

/// Run a blocking operation on a dedicated worker thread.
///
/// The closure must use finite I/O timeouts and check the cancellation token regularly.
pub fn spawn_operation<T, F>(work: F) -> OperationHandle<T>
where
    T: Send + 'static,
    F: FnOnce(CancellationToken, Sender<OperationEvent<T>>) -> Result<(), OperationFailure>
        + Send
        + 'static,
{
    let cancellation = CancellationToken::default();
    let worker_token = cancellation.clone();
    let (sender, events) = mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = sender.send(OperationEvent::Started);
        let result = work(worker_token.clone(), sender.clone());
        let terminal = if worker_token.is_cancelled() {
            OperationEvent::Cancelled
        } else {
            match result {
                Ok(()) => OperationEvent::Completed,
                Err(failure) => OperationEvent::Failed(failure),
            }
        };
        let _ = sender.send(terminal);
    });

    OperationHandle {
        cancellation,
        events,
        worker: Some(worker),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn operation_reports_start_and_completion() {
        let handle = spawn_operation::<(), _>(|_, _| Ok(()));
        assert_eq!(handle.events().recv().unwrap(), OperationEvent::Started);
        assert_eq!(handle.events().recv().unwrap(), OperationEvent::Completed);
        handle.join().unwrap();
    }

    #[test]
    fn cancellation_is_visible_to_worker() {
        let handle = spawn_operation::<(), _>(|token, _| {
            while !token.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        });
        assert_eq!(handle.events().recv().unwrap(), OperationEvent::Started);
        handle.cancellation_token().cancel();
        assert_eq!(handle.events().recv().unwrap(), OperationEvent::Cancelled);
        handle.join().unwrap();
    }
}
