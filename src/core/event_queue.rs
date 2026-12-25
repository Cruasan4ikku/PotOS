use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub struct SpscQueue<const N: usize> {
    events: [AtomicU64; N],
    head: AtomicUsize,
    tail: AtomicUsize,
    dropped: AtomicU64,
}

impl<const N: usize> SpscQueue<N> {
    pub const fn new() -> Self {
        Self {
            events: [const { AtomicU64::new(0) }; N],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    pub fn push(&self, event: u64) -> bool {
        if N < 2 {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let head = self.head.load(Ordering::Relaxed);
        let next = (head + 1) % N;
        if next == self.tail.load(Ordering::Acquire) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }

        self.events[head].store(event, Ordering::Relaxed);
        self.head.store(next, Ordering::Release);
        true
    }

    pub fn pop(&self) -> Option<u64> {
        if N < 2 {
            return None;
        }
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }

        let event = self.events[tail].load(Ordering::Relaxed);
        self.tail.store((tail + 1) % N, Ordering::Release);
        Some(event)
    }

    pub fn peek(&self) -> Option<u64> {
        if N < 2 {
            return None;
        }
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }

        Some(self.events[tail].load(Ordering::Relaxed))
    }

    pub fn take_dropped(&self) -> u64 {
        self.dropped.swap(0, Ordering::Relaxed)
    }
}

impl<const N: usize> Default for SpscQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_preserves_order_across_wraps() {
        let queue = SpscQueue::<4>::new();
        for value in 0..100u64 {
            assert!(queue.push(value));
            assert_eq!(queue.pop(), Some(value));
        }
    }

    #[test]
    fn queue_reports_full_and_recovers_after_consumption() {
        let queue = SpscQueue::<4>::new();
        assert!(queue.push(10));
        assert!(queue.push(20));
        assert!(queue.push(30));
        assert!(!queue.push(40));
        assert_eq!(queue.take_dropped(), 1);
        assert_eq!(queue.pop(), Some(10));
        assert!(queue.push(40));
        assert_eq!(queue.pop(), Some(20));
        assert_eq!(queue.pop(), Some(30));
        assert_eq!(queue.pop(), Some(40));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn peek_does_not_consume_an_event() {
        let queue = SpscQueue::<4>::new();
        assert!(queue.push(10));
        assert_eq!(queue.peek(), Some(10));
        assert_eq!(queue.peek(), Some(10));
        assert_eq!(queue.pop(), Some(10));
        assert_eq!(queue.peek(), None);
    }

    #[test]
    fn queue_does_not_lose_values_under_spsc_stress() {
        const COUNT: u64 = 100_000;
        let queue = std::sync::Arc::new(SpscQueue::<64>::new());
        let producer_queue = std::sync::Arc::clone(&queue);
        let producer = std::thread::spawn(move || {
            for value in 0..COUNT {
                while !producer_queue.push(value) {
                    std::thread::yield_now();
                }
            }
        });

        for expected in 0..COUNT {
            loop {
                if let Some(actual) = queue.pop() {
                    assert_eq!(actual, expected);
                    break;
                }
                std::thread::yield_now();
            }
        }
        producer.join().unwrap();
        assert_eq!(queue.pop(), None);
    }
}
