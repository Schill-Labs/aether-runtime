//! Wait-free single-producer / single-consumer queues used between the game thread and the
//! audio thread. Nothing here locks, allocates after construction, or blocks.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

struct Shared<T> {
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
    /// Next slot the consumer reads (monotonic).
    head: AtomicUsize,
    /// Next slot the producer writes (monotonic).
    tail: AtomicUsize,
}

// SAFETY: a slot is only written by the single producer before `tail` is published (Release) and
// only read by the single consumer after it observes that `tail` (Acquire); the symmetric rule
// holds for `head`. So no slot is ever accessed from two threads at once.
unsafe impl<T: Send> Send for Shared<T> {}
unsafe impl<T: Send> Sync for Shared<T> {}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        let head = *self.head.get_mut();
        let tail = *self.tail.get_mut();
        let cap = self.slots.len();
        for i in head..tail {
            // SAFETY: slots in [head, tail) were written and never consumed.
            unsafe { (*self.slots[i % cap].get()).assume_init_drop() };
        }
    }
}

/// Sending half of an SPSC queue.
pub struct Producer<T> {
    shared: Arc<Shared<T>>,
}

/// Receiving half of an SPSC queue.
pub struct Consumer<T> {
    shared: Arc<Shared<T>>,
}

/// Create a bounded queue holding at most `capacity` items.
pub fn channel<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    let capacity = capacity.max(2);
    let slots: Box<[UnsafeCell<MaybeUninit<T>>]> =
        (0..capacity).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
    let shared = Arc::new(Shared {
        slots,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (
        Producer { shared: shared.clone() },
        Consumer { shared },
    )
}

impl<T> Producer<T> {
    /// Push without blocking; returns the item back when the queue is full.
    pub fn push(&mut self, item: T) -> Result<(), T> {
        let s = &*self.shared;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        let cap = s.slots.len();
        if tail.wrapping_sub(head) >= cap {
            return Err(item);
        }
        // SAFETY: slot `tail % cap` is not visible to the consumer until `tail` is published.
        unsafe { (*s.slots[tail % cap].get()).write(item) };
        s.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Free slots right now (a lower bound; the consumer may free more at any time).
    pub fn free_slots(&self) -> usize {
        let s = &*self.shared;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        s.slots.len() - tail.wrapping_sub(head)
    }
}

impl<T> Consumer<T> {
    /// Pop without blocking.
    pub fn pop(&mut self) -> Option<T> {
        let s = &*self.shared;
        let head = s.head.load(Ordering::Relaxed);
        let tail = s.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let cap = s.slots.len();
        // SAFETY: the producer published this slot with a Release store of `tail`.
        let item = unsafe { (*s.slots[head % cap].get()).assume_init_read() };
        s.head.store(head.wrapping_add(1), Ordering::Release);
        Some(item)
    }

    pub fn len(&self) -> usize {
        let s = &*self.shared;
        s.tail.load(Ordering::Acquire).wrapping_sub(s.head.load(Ordering::Relaxed))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// ---------------------------------------------------------------------------------------------
// f32 sample ring (streaming decode worker -> audio thread)
// ---------------------------------------------------------------------------------------------

struct FloatShared {
    data: Box<[AtomicU32]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

/// Writing half of a sample ring (decoder worker thread).
pub struct FloatWriter {
    shared: Arc<FloatShared>,
}

/// Reading half of a sample ring (audio thread).
pub struct FloatReader {
    shared: Arc<FloatShared>,
}

/// Create a sample ring with at least `min_capacity` samples (rounded up to a power of two).
pub fn float_ring(min_capacity: usize) -> (FloatWriter, FloatReader) {
    let cap = min_capacity.max(16).next_power_of_two();
    let data: Box<[AtomicU32]> = (0..cap).map(|_| AtomicU32::new(0)).collect();
    let shared = Arc::new(FloatShared {
        data,
        mask: cap - 1,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (FloatWriter { shared: shared.clone() }, FloatReader { shared })
}

impl FloatWriter {
    pub fn capacity(&self) -> usize {
        self.shared.data.len()
    }

    pub fn free(&self) -> usize {
        let s = &*self.shared;
        s.data.len() - s.tail.load(Ordering::Relaxed).wrapping_sub(s.head.load(Ordering::Acquire))
    }

    /// Write as many samples as fit; returns how many were written.
    pub fn write(&mut self, samples: &[f32]) -> usize {
        let s = &*self.shared;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        let free = s.data.len() - tail.wrapping_sub(head);
        let n = free.min(samples.len());
        for (i, &v) in samples[..n].iter().enumerate() {
            s.data[(tail.wrapping_add(i)) & s.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        s.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// True while the reader half still exists.
    pub fn reader_alive(&self) -> bool {
        Arc::strong_count(&self.shared) > 1
    }
}

impl FloatReader {
    pub fn available(&self) -> usize {
        let s = &*self.shared;
        s.tail.load(Ordering::Acquire).wrapping_sub(s.head.load(Ordering::Relaxed))
    }

    pub fn capacity(&self) -> usize {
        self.shared.data.len()
    }

    /// Read up to `out.len()` samples; returns how many were read.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let s = &*self.shared;
        let head = s.head.load(Ordering::Relaxed);
        let tail = s.tail.load(Ordering::Acquire);
        let n = tail.wrapping_sub(head).min(out.len());
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(s.data[(head.wrapping_add(i)) & s.mask].load(Ordering::Relaxed));
        }
        s.head.store(head.wrapping_add(n), Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_preserves_order_and_reports_full() {
        let (mut p, mut c) = channel::<u32>(4);
        for i in 0..4 {
            p.push(i).unwrap();
        }
        assert_eq!(p.push(99), Err(99));
        assert_eq!(c.pop(), Some(0));
        p.push(4).unwrap();
        let rest: Vec<u32> = std::iter::from_fn(|| c.pop()).collect();
        assert_eq!(rest, vec![1, 2, 3, 4]);
        assert!(c.pop().is_none());
    }

    #[test]
    fn queue_across_threads_delivers_every_item_in_order() {
        let (mut p, mut c) = channel::<Box<u64>>(64);
        let t = std::thread::spawn(move || {
            let mut sent = 0u64;
            while sent < 20_000 {
                if p.push(Box::new(sent)).is_ok() {
                    sent += 1;
                } else {
                    std::thread::yield_now();
                }
            }
        });
        let mut expect = 0u64;
        while expect < 20_000 {
            if let Some(v) = c.pop() {
                assert_eq!(*v, expect);
                expect += 1;
            } else {
                std::thread::yield_now();
            }
        }
        t.join().unwrap();
    }

    #[test]
    fn dropping_queue_drops_unconsumed_items() {
        let marker = Arc::new(());
        let (mut p, c) = channel::<Arc<()>>(8);
        p.push(marker.clone()).unwrap();
        p.push(marker.clone()).unwrap();
        assert_eq!(Arc::strong_count(&marker), 3);
        drop(p);
        drop(c);
        assert_eq!(Arc::strong_count(&marker), 1);
    }

    #[test]
    fn float_ring_round_trips_and_wraps() {
        let (mut w, mut r) = float_ring(16);
        let mut next = 0.0f32;
        let mut expect = 0.0f32;
        for _ in 0..50 {
            let chunk: Vec<f32> = (0..10).map(|_| { next += 1.0; next }).collect();
            assert_eq!(w.write(&chunk), 10);
            let mut out = [0.0f32; 10];
            assert_eq!(r.read(&mut out), 10);
            for v in out {
                expect += 1.0;
                assert_eq!(v, expect);
            }
        }
        assert!(w.reader_alive());
        drop(r);
        assert!(!w.reader_alive());
    }
}
