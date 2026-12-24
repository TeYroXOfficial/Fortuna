//! Lists go to a queue of their own type only. After tequila 8fee222263 (GPL-3.0).

use super::*;

/// The D3D12 list type host queue `queue` runs (`crate::queues`): direct
/// for [`crate::queues::GRAPHICS`], [`crate::queues::compute_type`] for the
/// compute queue.
fn queue_list_type(queue: usize) -> D3D12_COMMAND_LIST_TYPE {
    if queue == crate::queues::COMPUTE { crate::queues::compute_type() } else { D3D12_COMMAND_LIST_TYPE_DIRECT }
}

/// Which of `types` (the lists of one `ExecuteCommandLists`, `None` for a
/// list left out) may not go to a queue running lists of type `queue`:
/// their places. D3D12 removes the device (`DXGI_ERROR_INVALID_CALL`,
/// `0x887A0001`) for a list of another type than its queue's.
fn mistyped(queue: D3D12_COMMAND_LIST_TYPE, types: impl Iterator<Item = Option<D3D12_COMMAND_LIST_TYPE>>) -> Vec<usize> {
    types.enumerate().filter_map(|(i, t)| t.is_some_and(|t| t != queue).then_some(i)).collect()
}

/// `lists` as they go to host queue `queue`, less any list of another type
/// than the queue's (`LARP_LIST_TYPE_GUARD`, default on): such a list,
/// whichever path made it, would remove the device; left out, its work is
/// lost and the error is logged and counted instead. With nothing
/// mistyped (always, where the lists are made right) the lists as given.
pub(super) fn typed_for_queue(queue: usize, lists: &[Option<ID3D12CommandList>]) -> std::borrow::Cow<'_, [Option<ID3D12CommandList>]> {
    static ON: OnceLock<bool> = OnceLock::new();
    static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
    if !*ON.get_or_init(|| {
        let on = std::env::var_os("LARP_LIST_TYPE_GUARD").is_none_or(|v| v != "0");
        tracing::info!(on, "submissions: lists of another type than their queue's left out (LARP_LIST_TYPE_GUARD)");
        on
    }) {
        return std::borrow::Cow::Borrowed(lists);
    }
    let want = queue_list_type(queue);
    // SAFETY: plain queries of live lists.
    let bad = mistyped(want, lists.iter().map(|l| l.as_ref().map(|l| unsafe { l.GetType() })));
    if bad.is_empty() {
        return std::borrow::Cow::Borrowed(lists);
    }
    let total = LEFT_OUT.fetch_add(bad.len() as u64, Ordering::Relaxed) + bad.len() as u64;
    if total <= 16 || total.is_power_of_two() {
        tracing::error!(
            queue = crate::queues::name(queue),
            want = want.0,
            places = ?bad,
            total,
            "submissions: lists of another type than their queue's left out (they would remove the device with DXGI_ERROR_INVALID_CALL); a host list was made or reused for the wrong queue"
        );
    }
    std::borrow::Cow::Owned(lists.iter().enumerate().filter(|(i, _)| !bad.contains(i)).map(|(_, l)| l.clone()).collect())
}

#[cfg(test)]
mod list_type_tests {
    use super::*;

    #[test]
    fn only_lists_of_another_type_than_the_queues_are_left_out() {
        let (direct, compute) = (Some(D3D12_COMMAND_LIST_TYPE_DIRECT), Some(D3D12_COMMAND_LIST_TYPE_COMPUTE));
        // A compute queue given a direct list (a graphics title list's host
        // list, or one reused from the other type's pool): that one.
        assert_eq!(mistyped(D3D12_COMMAND_LIST_TYPE_COMPUTE, [compute, direct, None, compute].into_iter()), vec![1]);
        // A direct queue given a compute list.
        assert_eq!(mistyped(D3D12_COMMAND_LIST_TYPE_DIRECT, [direct, compute, compute].into_iter()), vec![1, 2]);
        // Right types, and lists left out (`None`): nothing.
        assert!(mistyped(D3D12_COMMAND_LIST_TYPE_DIRECT, [direct, None, direct].into_iter()).is_empty());
        assert!(mistyped(D3D12_COMMAND_LIST_TYPE_COMPUTE, std::iter::empty()).is_empty());
    }

    #[test]
    fn the_queues_run_their_own_list_types() {
        assert_eq!(queue_list_type(crate::queues::GRAPHICS), D3D12_COMMAND_LIST_TYPE_DIRECT);
        assert_eq!(queue_list_type(crate::queues::COMPUTE), crate::queues::compute_type());
    }
}
