pub const PCM_QUEUE_CAPACITY_SAMPLES: usize = 8_192;

pub fn apply_volume(sample: i16, percent: u8) -> i16 {
    (i32::from(sample) * i32::from(percent.min(100)) / 100) as i16
}

pub struct PcmQueue {
    head: usize,
    length: usize,
    samples: [i16; PCM_QUEUE_CAPACITY_SAMPLES],
}

impl PcmQueue {
    pub const fn new() -> Self {
        Self {
            head: 0,
            length: 0,
            samples: [0; PCM_QUEUE_CAPACITY_SAMPLES],
        }
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.length = 0;
    }

    pub fn len(&self) -> usize {
        self.length
    }

    pub fn remaining_capacity(&self) -> usize {
        PCM_QUEUE_CAPACITY_SAMPLES - self.length
    }

    pub fn push(&mut self, sample: i16) -> bool {
        if self.length == PCM_QUEUE_CAPACITY_SAMPLES {
            return false;
        }
        let tail = (self.head + self.length) % PCM_QUEUE_CAPACITY_SAMPLES;
        self.samples[tail] = sample;
        self.length += 1;
        true
    }

    pub fn pop(&mut self) -> Option<i16> {
        if self.length == 0 {
            return None;
        }
        let sample = self.samples[self.head];
        self.head = (self.head + 1) % PCM_QUEUE_CAPACITY_SAMPLES;
        self.length -= 1;
        Some(sample)
    }
}

impl Default for PcmQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{PCM_QUEUE_CAPACITY_SAMPLES, PcmQueue, apply_volume};

    #[test]
    fn volume_scales_samples_and_clamps_to_full_scale() {
        assert_eq!(apply_volume(20_000, 50), 10_000);
        assert_eq!(apply_volume(-20_000, 25), -5_000);
        assert_eq!(apply_volume(12_345, 0), 0);
        assert_eq!(apply_volume(-12_345, 255), -12_345);
    }

    #[test]
    fn pcm_queue_preserves_order_across_wraparound_and_reports_full() {
        let mut queue = PcmQueue::new();
        for sample in 0..PCM_QUEUE_CAPACITY_SAMPLES {
            assert!(queue.push(sample as i16));
        }
        assert_eq!(queue.remaining_capacity(), 0);
        assert!(!queue.push(-1));

        for sample in 0..PCM_QUEUE_CAPACITY_SAMPLES / 2 {
            assert_eq!(queue.pop(), Some(sample as i16));
        }
        for sample in PCM_QUEUE_CAPACITY_SAMPLES..PCM_QUEUE_CAPACITY_SAMPLES * 3 / 2 {
            assert!(queue.push(sample as i16));
        }
        for sample in PCM_QUEUE_CAPACITY_SAMPLES / 2..PCM_QUEUE_CAPACITY_SAMPLES * 3 / 2 {
            assert_eq!(queue.pop(), Some(sample as i16));
        }
        assert_eq!(queue.pop(), None);
    }
}
