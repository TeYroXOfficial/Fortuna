//! The copy queue's thread: closing and sending its lists, its fence signals
//! and the fed heap's merging, beside the title's submitting thread.
//!
//! Measured on a Ryzen 9 9950X driving through the city, those cost the
//! submitting thread 2.1 ms a frame, and nothing on it needs their result:
//! a host queue told to wait for the copy fence waits on the card whether or
//! not the signal is on the copy queue yet. Everything the copy queue gets
//! goes through here in the order it was given (under the submission lock),
//! so the queue sees what it saw from one thread.
//!
//! A submission is counted finished only behind its wait for the copy fence
//! ([`Host::behind_copies`]), whose signal is given last: what its copies
//! use is kept until this thread is done with it.
//!
//! Only with `LARP_COPY_THREAD=1`; else on the submitting thread. It took 1.3 ms
//! a frame off that thread but gained no frames: 45.9 fps against 48.6 on 32
//! threads, 42.3 against 43.9 on 12 (one run each), with the card waiting
//! longer for the copies (1.41 ms a frame against 1.07).

use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;

/// A recorded list to close and send, with the tile mappings' fence value
/// the queue waits for first.
pub(super) struct Closing {
    pub(super) small: Small,
    pub(super) zeros: Vec<(ID3D12Resource, u64)>,
    pub(super) counts: [u64; 2 * COPY_CLASSES],
    pub(super) tiles: Option<u64>,
}

enum Op {
    Heap(u64, crate::heapfeed::Drained),
    Send(u64, Closing),
    Signal(u64),
}

struct Sender {
    /// The host the thread sends for (tests make others).
    host: usize,
    to: mpsc::Sender<Op>,
}

/// What was given and is not done: all of it, and the heap's drains.
static LEFT: AtomicUsize = AtomicUsize::new(0);
static HEAPS: AtomicUsize = AtomicUsize::new(0);

fn wanted(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "on"))
}

fn sender(host: &Host) -> Option<&'static Sender> {
    static SENDER: OnceLock<Option<Sender>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            if !wanted(std::env::var("LARP_COPY_THREAD").ok().as_deref()) {
                return None;
            }
            let host = super::host()?;
            let (to, ops) = mpsc::channel();
            let made = std::thread::Builder::new().name("larp-copy-send".into()).spawn(move || run(host, &ops));
            if let Err(e) = made {
                tracing::warn!(error = %e, "copy queue: no thread of its own; sent by the submitting one");
                return None;
            }
            tracing::info!("copy queue: lists merged, closed and sent on a thread of their own (LARP_COPY_THREAD)");
            Some(Sender { host: std::ptr::from_ref(host) as usize, to })
        })
        .as_ref()
        .filter(|s| s.host == std::ptr::from_ref(host) as usize)
}

fn run(host: &'static Host, ops: &mpsc::Receiver<Op>) {
    // SAFETY: this thread's own priority: the card waits for what it sends.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
    while let Ok(op) = ops.recv() {
        let heap = matches!(op, Op::Heap(..));
        // The card would wait for ever for a signal lost to a panic.
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match op {
            Op::Heap(number, drained) => {
                let mut batch = CopyBatch::new();
                drained.finish(|copies| batch.record(host, copies, false));
                batch.flush_with(|small, _, counts| {
                    Closing { small, zeros: Vec::new(), counts, tiles: None }.run(host, number);
                });
            }
            Op::Send(number, closing) => closing.run(host, number),
            Op::Signal(value) => signal_now(host, value),
        }));
        if done.is_err() {
            fail(format_args!("the copy queue's thread panicked"));
        }
        if heap {
            HEAPS.fetch_sub(1, Ordering::Release);
        }
        LEFT.fetch_sub(1, Ordering::Release);
    }
}

fn give(sender: &Sender, op: Op) {
    LEFT.fetch_add(1, Ordering::Relaxed);
    if sender.to.send(op).is_err() {
        fail(format_args!("the copy queue's thread has ended"));
    }
}

fn signal_now(host: &Host, value: u64) {
    let _timed = crate::submitzones::enter(crate::submitzones::Place::CopySignal);
    // SAFETY: our queue and its fence.
    if let Err(e) = unsafe { host.copy_queue.Signal(&host.copy_fence, value) } {
        fail(format_args!("the copy queue's fence could not be signalled ({e})"));
    }
}

/// `closing` behind everything given before it. Under the submission lock,
/// as everything here.
pub(super) fn send(host: &Host, number: u64, closing: Closing) {
    match sender(host) {
        Some(s) => give(s, Op::Send(number, closing)),
        None => closing.run(host, number),
    }
}

/// The copy fence at `value` behind everything given before it.
pub(super) fn signal(host: &Host, value: u64) {
    match sender(host) {
        Some(s) => give(s, Op::Signal(value)),
        None => signal_now(host, value),
    }
}

/// The fed heap's writes of submission `number`, merged and sent there;
/// given back where the caller is to do it.
pub(super) fn heap(host: &Host, number: u64, drained: crate::heapfeed::Drained) -> Option<crate::heapfeed::Drained> {
    let Some(s) = sender(host) else {
        return Some(drained);
    };
    HEAPS.fetch_add(1, Ordering::Relaxed);
    give(s, Op::Heap(number, drained));
    None
}

/// Until the last drain of the heap given is done ([`crate::heapfeed::Drained`]).
pub(super) fn heap_idle() {
    wait(&HEAPS);
}

/// Until everything given is on the copy queue.
pub(super) fn idle() {
    wait(&LEFT);
}

fn wait(left: &AtomicUsize) {
    if left.load(Ordering::Acquire) == 0 {
        return;
    }
    let _timed = crate::submitzones::enter(crate::submitzones::Place::CopyWait);
    let mut spins = 0u32;
    while left.load(Ordering::Acquire) != 0 {
        spins += 1;
        if spins < 256 {
            std::hint::spin_loop();
        } else if spins < 2048 {
            std::thread::yield_now();
        } else {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_is_only_there_when_asked_for() {
        for (value, on) in [(None, false), (Some("0"), false), (Some("what"), false), (Some("1"), true), (Some("on"), true)] {
            assert_eq!(wanted(value), on, "{value:?}");
        }
    }

    /// Lists, waits and signals given in turn reach the card in that order:
    /// the last of many copies to one place is what it holds at the signal.
    /// Counts a submission of its own, so never beside the other tests.
    #[test]
    #[ignore = "alone: LARP_D3D12_DEBUG=1 ... copies_given_in_turn --include-ignored"]
    fn copies_given_in_turn_land_in_that_order() {
        let Some(host) = super::super::host() else { return };
        let _guard = host.submitted.lock().unwrap_or_else(|e| e.into_inner());
        let (upload, data) = host.upload_buffer(Pool::Upload, 4096).expect("upload memory");
        let words = data.cast::<u32>();
        // SAFETY: 1024 words of our own mapping.
        unsafe { (0..1024).for_each(|i| words.add(i).write(i as u32 + 1)) };
        let back = super::super::wait_test_support::transfer_word(host, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
        for i in 0..1024u64 {
            host.copy_send(number, &[CopyUp {
                class: CopyClass::Object, from: &upload, to: &back, offset: i * 4, at: 0, len: 4,
            }]);
        }
        host.signal_copies();
        idle();
        let value = host.copy_sent.load(Ordering::Acquire);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        // SAFETY: our fence.
        while unsafe { host.copy_fence.GetCompletedValue() } < value {
            assert!(std::time::Instant::now() < deadline, "the copies were not signalled");
            std::thread::yield_now();
        }
        let mut read = std::ptr::null_mut();
        // SAFETY: the copies have finished.
        let got = unsafe {
            back.Map(0, None, Some(&mut read)).unwrap();
            let got = read.cast::<u32>().read_volatile();
            back.Unmap(0, None);
            got
        };
        FINISHED.fetch_max(number, Ordering::Release);
        assert_eq!(got, 1024);
        assert_eq!(host.log_messages(), None);
    }
}
