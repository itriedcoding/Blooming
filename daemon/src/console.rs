use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use tokio::sync::{broadcast, Notify};

#[derive(Clone, Debug)]
pub enum ConsoleEvent {
    Line(String),
    Status(String),
}

/// Per-server console fan-out. A single Docker attach task feeds every open
/// panel console; the last subscriber leaving stops the task again.
pub struct ConsoleHub {
    buffer: Mutex<VecDeque<String>>,
    tx: broadcast::Sender<ConsoleEvent>,
    subscribers: AtomicUsize,
    attached: AtomicBool,
    stop: Notify,
}

const HISTORY_LINES: usize = 200;

impl Default for ConsoleHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            buffer: Mutex::new(VecDeque::with_capacity(HISTORY_LINES)),
            tx,
            subscribers: AtomicUsize::new(0),
            attached: AtomicBool::new(false),
            stop: Notify::new(),
        }
    }

    pub fn history(&self) -> Vec<String> {
        self.buffer
            .lock()
            .expect("console buffer")
            .iter()
            .cloned()
            .collect()
    }

    pub fn push(&self, line: String) {
        {
            let mut buffer = self.buffer.lock().expect("console buffer");
            if buffer.len() >= HISTORY_LINES {
                buffer.pop_front();
            }
            buffer.push_back(line.clone());
        }
        let _ = self.tx.send(ConsoleEvent::Line(line));
    }

    pub fn push_status(&self, status: &str) {
        let _ = self.tx.send(ConsoleEvent::Status(status.to_string()));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ConsoleEvent> {
        self.tx.subscribe()
    }

    pub fn add_subscriber(&self) -> usize {
        self.subscribers.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn remove_subscriber(&self) -> usize {
        let remaining = self
            .subscribers
            .fetch_sub(1, Ordering::SeqCst)
            .saturating_sub(1);
        if remaining == 0 {
            self.stop.notify_waiters();
        }
        remaining
    }

    pub fn subscribers(&self) -> usize {
        self.subscribers.load(Ordering::Relaxed)
    }

    /// Returns true when the caller should start the Docker attach task.
    pub fn begin_attach(&self) -> bool {
        !self.attached.swap(true, Ordering::SeqCst)
    }

    pub fn end_attach(&self) {
        self.attached.store(false, Ordering::SeqCst);
    }

    pub fn is_attached(&self) -> bool {
        self.attached.load(Ordering::Relaxed)
    }

    pub fn stop_future(&self) -> tokio::sync::futures::Notified<'_> {
        self.stop.notified()
    }

    /// Drop the replay buffer without stopping attached readers.
    pub fn clear(&self) {
        self.buffer.lock().expect("console buffer").clear();
    }

    /// Reset the hub when the container is recreated.
    pub fn reset(&self) {
        self.buffer.lock().expect("console buffer").clear();
        self.stop.notify_waiters();
    }
}
