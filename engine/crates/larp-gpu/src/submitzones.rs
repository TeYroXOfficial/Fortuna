//! The submit path's zones in the profiler (builds that are its client,
//! `larp_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;
use larp_tracy::Zone;

/// A place or stage that has a zone.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, waiting for its lists to be
    /// translated (and translating some of them).
    Translate,
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
    // Parts of `TextureSend` and `SmallSend`.
    HeapTake,
    HeapMerge,
    HeapWriters,
    HeapRecord,
    CopyFlush,
    CopySignal,
    TileSends,
    MipsUpkeep,
    MipsLand,
    MipsRecord,
    MipsSlots,
    TexDrain,
    TexDue,
    TexLinger,
    /// Waiting for the copy queue's thread (`host::copy_sender`).
    CopyWait,
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
}

fn of(place: Place) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Translate => at!("the title's ExecuteCommandLists: lists being translated"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
        Place::HeapTake => at!("submit: heap: queues taken"),
        Place::HeapMerge => at!("submit: heap: writes merged into staging"),
        Place::HeapWriters => at!("submit: heap: wait for writers"),
        Place::HeapRecord => at!("submit: heap: copies recorded"),
        Place::CopyFlush => at!("submit: copy queue: list sent"),
        Place::CopySignal => at!("submit: copy queue: signal"),
        Place::TileSends => at!("submit: tile mappings sent"),
        Place::MipsUpkeep => at!("submit: mips: upkeep"),
        Place::MipsLand => at!("submit: mips: wait for needed"),
        Place::MipsRecord => at!("submit: mips: copies recorded"),
        Place::MipsSlots => at!("submit: mips: slots remade"),
        Place::TexDrain => at!("submit: texture events drained"),
        Place::TexDue => at!("submit: texture slots due"),
        Place::TexLinger => at!("submit: texture slots lingered"),
        Place::CopyWait => at!("wait: the copy queue's thread"),
    })
}

/// With `LARP_CARD_TIMES`, the same places timed for the log, each without
/// the places entered inside it: nanoseconds and times entered.
static TIMES: [[AtomicU64; 2]; PLACES] = [const { [const { AtomicU64::new(0) }; 2] }; PLACES];
const PLACES: usize = Place::CopyWait as usize + 1;
const NAMES: [&str; PLACES] = [
    "the submission lock", "card order", "late_blocked", "sweep", "make_waiting", "write-watch asking", "steps",
    "preludes", "flushes", "snapshots", "pieces_send", "texture_send", "small_send", "card_before",
    "execute and signal", "after the send", "waited-for submission", "lists being translated", "queue call",
    "joining the line", "the wait under 256 lists", "lists reset", "release_held", "present", "queue Signal",
    "queue Wait", "frame event wait",
    "heap: queues taken",
    "heap: writes merged into staging",
    "heap: wait for writers",
    "heap: copies recorded",
    "copy queue: list sent",
    "copy queue: signal",
    "tile mappings sent",
    "mips: upkeep",
    "mips: wait for needed",
    "mips: copies recorded",
    "mips: slots remade",
    "texture events drained",
    "texture slots due",
    "texture slots lingered",
    "wait for the copy thread",
];

thread_local! {
    /// The place this thread is in and since when.
    static AT: Cell<Option<(usize, Instant)>> = const { Cell::new(None) };
}

/// This thread goes from the place it is in to `next`; the one it left.
fn timed(next: Option<usize>) -> Option<usize> {
    let now = Instant::now();
    let left = AT.replace(next.map(|place| (place, now)));
    let (place, since) = left?;
    TIMES[place][0].fetch_add(now.duration_since(since).as_nanos() as u64, Relaxed);
    Some(place)
}

fn enter_timed(place: Place) -> Option<Option<usize>> {
    crate::cardzones::times().then(|| {
        TIMES[place as usize][1].fetch_add(1, Relaxed);
        timed(Some(place as usize))
    })
}

/// The frame lines' part, over `frames` frames.
pub(crate) fn report(frames: f64) {
    let mut all: Vec<(f64, f64, &str)> = TIMES
        .iter()
        .zip(NAMES)
        .map(|([ns, n], name)| (ns.swap(0, Relaxed) as f64 / 1e6 / frames, n.swap(0, Relaxed) as f64 / frames, name))
        .filter(|&(ms, ..)| ms >= 0.005)
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let all: Vec<String> = all.iter().map(|(ms, n, name)| format!("{name} {ms:.2} ({n:.1})")).collect();
    tracing::info!(
        "the layer's submission path by its stages (LARP_CARD_TIMES), ms a frame on all threads (times entered a \
         frame), each without the stages inside it: {}",
        all.join("; ")
    );
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    /// The place the log's timing goes back to ([`TIMES`]); none: not timed.
    back: Option<Option<usize>>,
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    let back = enter_timed(place);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, back };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened { zone: Some(zone), outer, back }
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    let back = enter_timed(Place::Lock);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, back };
    }
    let zone = larp_tracy::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened { zone: Some(zone), outer, back }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(back) = self.back {
            timed(back);
        }
        if !larp_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    if crate::cardzones::times() && AT.get().is_some() {
        TIMES[place as usize][1].fetch_add(1, Relaxed);
        timed(Some(place as usize));
    }
    if !larp_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    f()
}
