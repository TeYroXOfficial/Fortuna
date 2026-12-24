//! Where the card stands, for a GPU crash's report. The runtime says only
//! that the device is gone, and which submission had not finished; that is
//! hundreds of programs. Here each host list writes how far the card came
//! in it (`WriteBufferImmediate`) into memory of ours, which outlives the
//! device: when it is begun and when all of it is done. Two writes a list.
//!
//! `LARP_CRUMBS=2`: also before each compute program and each pass of
//! draws, so the report names those the card had begun and not finished.
//! The launcher sets it after a run that ended in a GPU crash.
//! `LARP_CRUMBS=0`: none.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

/// Lists that can be followed at once, each with two numbers.
const SLOTS: u32 = 8192;
/// Marks kept apart in one recording; later ones count as the last.
const MARKS: u32 = 0xfff;

/// 0: off, 1: a list's begin and end, 2: every mark.
pub(crate) fn level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| match std::env::var("LARP_CRUMBS").as_deref() {
        Ok("0") => 0,
        Ok("2") => 2,
        _ => 1,
    })
}

struct Board {
    _heap: Option<ID3D12Heap>,
    _buffer: ID3D12Resource,
    va: u64,
    /// `SLOTS` pairs: the last mark begun, the last done.
    at: *const AtomicU32,
}

// SAFETY: free-threaded objects, and memory that stays for the process.
unsafe impl Send for Board {}
unsafe impl Sync for Board {}

impl Board {
    fn new(device: &ID3D12Device) -> Option<Self> {
        Self::outliving(device).or_else(|| Self::read_back(device))
    }
    fn desc(size: usize, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        }
    }
    /// Over memory of the process, which stays whatever becomes of the device.
    fn outliving(device: &ID3D12Device) -> Option<Self> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let size = (SLOTS as usize * 8).next_multiple_of(0x10000);
        let device = device.cast::<ID3D12Device3>().ok()?;
        // SAFETY: the memory is given back only if nothing was made over it.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            if at.is_null() {
                return None;
            }
            let made = (|| {
                let heap: ID3D12Heap = device.OpenExistingHeapFromAddress(at).ok()?;
                let mut buffer: Option<ID3D12Resource> = None;
                let desc = Self::desc(size, D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER);
                device.CreatePlacedResource(&heap, 0, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer).ok()?;
                let buffer = buffer?;
                Some(Self { va: buffer.GetGPUVirtualAddress(), _heap: Some(heap), _buffer: buffer, at: at.cast() })
            })();
            if made.is_none() {
                VirtualFree(at, 0, MEM_RELEASE);
            }
            made
        }
    }
    fn read_back(device: &ID3D12Device) -> Option<Self> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = Self::desc(SLOTS as usize * 8, D3D12_RESOURCE_FLAG_NONE);
        let (mut buffer, mut at): (Option<ID3D12Resource>, _) = (None, std::ptr::null_mut());
        // SAFETY: plain object creation; a read-back buffer may stay mapped.
        unsafe {
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer).ok()?;
            let buffer = buffer?;
            buffer.Map(0, None, Some(&mut at)).ok()?;
            Some(Self { va: buffer.GetGPUVirtualAddress(), _heap: None, _buffer: buffer, at: at.cast() })
        }
    }
    fn read(&self, slot: u32) -> (u32, u32) {
        // SAFETY: a slot is below `SLOTS`; the card writes whole numbers.
        unsafe { ((*self.at.add(slot as usize * 2)).load(Relaxed), (*self.at.add(slot as usize * 2 + 1)).load(Relaxed)) }
    }
}

fn board() -> Option<&'static Board> {
    static BOARD: OnceLock<Option<Board>> = OnceLock::new();
    BOARD
        .get_or_init(|| {
            let board = Board::new(&crate::host::host()?.device);
            match &board {
                Some(b) => tracing::info!(level = level(), outlives_the_device = b._heap.is_some(), "the card's progress is written down for a GPU crash's report (LARP_CRUMBS)"),
                None => tracing::warn!("the card's progress is not written down: no memory for it (LARP_CRUMBS)"),
            }
            board
        })
        .as_ref()
}

/// Slots of lists that are gone, and the next never used.
static FREE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(0);

fn take_slot() -> Option<u32> {
    if let Some(slot) = FREE.lock().unwrap_or_else(|e| e.into_inner()).pop() {
        return Some(slot);
    }
    NEXT.fetch_update(Relaxed, Relaxed, |n| (n < SLOTS).then_some(n + 1)).ok()
}

/// What each mark's key is called.
static NAMES: Mutex<Option<HashMap<u64, Box<str>>>> = Mutex::new(None);

thread_local! {
    /// The keys this thread has named.
    static NAMED: std::cell::RefCell<std::collections::HashSet<u64>> = std::cell::RefCell::default();
}

/// What a host list keeps.
#[derive(Default)]
pub(crate) struct OnList {
    /// Its slot and 1; 0: none yet.
    slot: AtomicU32,
    /// The recording (from 1) above the last mark in it: what the card
    /// writes. 0 in the low bits: nothing marked yet.
    last: AtomicU32,
    key: AtomicU64,
    keys: Mutex<Vec<u64>>,
}

impl Drop for OnList {
    fn drop(&mut self) {
        if let Some(slot) = self.slot.get_mut().checked_sub(1) {
            FREE.lock().unwrap_or_else(|e| e.into_inner()).push(slot);
        }
    }
}

/// The number of a recording's first mark less one.
fn recording_after(last: u32) -> u32 {
    let n = (last | MARKS).wrapping_add(1);
    if n == 0 { MARKS + 1 } else { n }
}

impl OnList {
    /// For a list taken into use again.
    pub(crate) fn reset(&self) {
        if level() == 0 || self.last.load(Relaxed) & MARKS == 0 {
            return;
        }
        self.last.store(recording_after(self.last.load(Relaxed)), Relaxed);
        self.key.store(0, Relaxed);
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn write(&self, list: &ID3D12GraphicsCommandList, board: &Board, value: u32, done: bool, begun: bool) {
        let Some(slot) = self.slot.load(Relaxed).checked_sub(1) else { return };
        let Ok(list) = list.cast::<ID3D12GraphicsCommandList2>() else { return };
        let at = board.va + u64::from(slot) * 8;
        let one = |dest, mode| (D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: dest, Value: value }, mode);
        let (a, b) = (one(at + 4, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT), one(at, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN));
        // SAFETY: an open list; the numbers lie in the board's buffer.
        unsafe {
            if done {
                // All before this mark is done: the mark before it.
                let p = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Value: if begun { value - 1 } else { value }, ..a.0 };
                list.WriteBufferImmediate(1, &p, Some(&a.1));
            }
            if begun {
                list.WriteBufferImmediate(1, &b.0, Some(&b.1));
            }
        }
    }

    /// Before work of kind `key` is recorded into `list`, called `name`.
    #[inline(always)]
    pub(crate) fn mark(&self, list: &ID3D12GraphicsCommandList, key: u64, name: impl FnOnce() -> Cow<'static, str>) {
        let level = level();
        if level == 0 || (level == 1 && self.last.load(Relaxed) & MARKS != 0) || self.key.load(Relaxed) == key {
            return;
        }
        self.marked(list, key, name);
    }

    #[cold]
    fn marked(&self, list: &ID3D12GraphicsCommandList, key: u64, name: impl FnOnce() -> Cow<'static, str>) {
        let Some(board) = board() else { return };
        self.key.store(key, Relaxed);
        if self.slot.load(Relaxed) == 0 {
            let Some(slot) = take_slot() else { return };
            // (What a list before it wrote there is of no recording of this
            // one's: the numbers go on from it.)
            let (begun, done) = board.read(slot);
            self.last.store(recording_after(begun.max(done)), Relaxed);
            self.slot.store(slot + 1, Relaxed);
        }
        let last = self.last.load(Relaxed);
        if last & MARKS == MARKS - 1 {
            // The last number is the close's.
            return;
        }
        if level() == 2 && NAMED.with_borrow_mut(|n| n.insert(key)) {
            let name = name();
            NAMES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().entry(key).or_insert_with(|| name.into());
        }
        self.last.store(last + 1, Relaxed);
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).push(key);
        self.write(list, board, last + 1, last & MARKS != 0, true);
    }

    /// Behind everything `list` records.
    pub(crate) fn close(&self, list: &ID3D12GraphicsCommandList) {
        let last = self.last.load(Relaxed);
        if level() == 0 || last & MARKS == 0 {
            return;
        }
        if let Some(board) = board() {
            self.write(list, board, last | MARKS, true, false);
        }
    }

    /// How far the card came in it, for a crash's report. Waits for no lock.
    pub(crate) fn progress(&self) -> Option<Progress> {
        let slot = self.slot.load(Relaxed).checked_sub(1)?;
        let last = self.last.load(Relaxed);
        if last & MARKS == 0 {
            return None;
        }
        let (begun, done) = board()?.read(slot);
        let far = progress(last, begun, done);
        let Progress::Within { from, to, .. } = far else { return Some(far) };
        let keys = self.keys.try_lock().ok()?;
        let names = NAMES.try_lock().ok()?;
        let name = |k: &u64| names.as_ref().and_then(|n| n.get(k)).map_or_else(|| "?".to_owned(), ToString::to_string);
        let run = keys.get(from as usize..to as usize).unwrap_or_default();
        let what = if level() == 2 { run.iter().rev().take(24).map(name).collect() } else { Vec::new() };
        Some(Progress::Within { from, to, what })
    }
}

/// How far the card came in a list.
#[derive(Debug, PartialEq)]
pub(crate) enum Progress {
    NotBegun,
    Done,
    /// Begun, with the marks `from..to` begun and not known to be done, and
    /// what they are, the newest first.
    Within { from: u32, to: u32, what: Vec<String> },
}

impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotBegun => f.write_str("not begun"),
            Self::Done => f.write_str("done"),
            Self::Within { what, .. } if what.is_empty() => f.write_str("THE CARD STOPPED IN IT"),
            Self::Within { from, to, what } => write!(f, "THE CARD STOPPED IN IT, in {} stretches begun and not done (from {from}), newest first {what:?}", to - from),
        }
    }
}

fn progress(last: u32, begun: u32, done: u32) -> Progress {
    let recording = last & !MARKS;
    let of = |n: u32| (n & !MARKS == recording).then_some(n & MARKS);
    match (of(begun), of(done)) {
        (_, Some(MARKS)) => Progress::Done,
        (None, _) => Progress::NotBegun,
        (Some(to), done) => Progress::Within { from: done.unwrap_or(0).min(to), to, what: Vec::new() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_another_recording_say_nothing_of_this_one() {
        let r = recording_after(0);
        assert_eq!(r, MARKS + 1);
        assert_eq!(progress(r + 5, 0, 0), Progress::NotBegun);
        assert_eq!(progress(r + 5, r + 3, 0), Progress::Within { from: 0, to: 3, what: vec![] });
        assert_eq!(progress(r + 5, r + 4, r + 2), Progress::Within { from: 2, to: 4, what: vec![] });
        assert_eq!(progress(r + 5, r + 5, r | MARKS), Progress::Done);
        let next = recording_after(r + 5);
        assert_eq!(progress(next + 1, r + 5, r | MARKS), Progress::NotBegun);
        assert_eq!(recording_after(u32::MAX), MARKS + 1, "0 is what an unused slot holds");
    }

    /// Lists on the card: one done, one never sent, one used again.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn the_card_writes_how_far_it_came() {
        let host = crate::host::host().unwrap();
        let device = &host.device;
        // SAFETY: plain objects of this test, waited for before they go.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let new = || {
                let a: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &a, None).unwrap();
                (a, l, OnList::default())
            };
            let record = |l: &ID3D12GraphicsCommandList, on: &OnList| {
                for key in 1..4 {
                    on.mark(l, key, || Cow::Borrowed("work"));
                }
                on.close(l);
                l.Close().unwrap();
            };
            let (sent, kept) = (new(), new());
            record(&sent.1, &sent.2);
            record(&kept.1, &kept.2);
            let run = |l: &ID3D12GraphicsCommandList, value| {
                queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                queue.Signal(&fence, value).unwrap();
                fence.SetEventOnCompletion(value, windows::Win32::Foundation::HANDLE::default()).unwrap();
            };
            run(&sent.1, 1);
            assert_eq!((sent.2.progress(), kept.2.progress()), (Some(Progress::Done), Some(Progress::NotBegun)));
            sent.0.Reset().unwrap();
            sent.1.Reset(&sent.0, None).unwrap();
            sent.2.reset();
            assert_eq!(sent.2.progress(), None);
            // Not closed for the board: as a list the card stands in.
            sent.2.mark(&sent.1, 7, || Cow::Borrowed("long work"));
            sent.1.Close().unwrap();
            assert_eq!(sent.2.progress(), Some(Progress::NotBegun));
            run(&sent.1, 2);
            assert!(matches!(sent.2.progress(), Some(Progress::Within { from: 0, to: 1, .. })));
        }
        assert_eq!(host.log_messages(), None);
    }
}
