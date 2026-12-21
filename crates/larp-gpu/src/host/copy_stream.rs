//! Bypass the copy-span planner when uploads are already disjoint.

use super::{CopySpan, copy_spans};

pub(super) struct Upload {
    pub(super) to: usize,
    pub(super) from: usize,
    pub(super) at: u64,
    pub(super) offset: u64,
    pub(super) len: u64,
    pub(super) class: usize,
}

pub(super) enum Plan {
    Direct(usize),
    Spans(Vec<CopySpan>),
}

/// The common case is grouped by destination, with increasing offsets.
fn linear(n: usize, upload: &impl Fn(usize) -> Upload) -> bool {
    let mut previous = None;
    for index in 0..n {
        let c = upload(index);
        let Some(end) = c.at.checked_add(c.len) else { return false };
        if c.len == 0 || previous.is_some_and(|(to, end)| c.to < to || (c.to == to && c.at < end)) {
            return false;
        }
        previous = Some((c.to, end));
    }
    true
}

/// Also accept interleaved uploads when each destination is ordered on its
/// own. Keep the number of comparisons per upload bounded.
fn interleaved(n: usize, upload: &impl Fn(usize) -> Upload) -> bool {
    let mut ends = [(0usize, 0u64); 8];
    let mut used = 0;
    for index in 0..n {
        let c = upload(index);
        let Some(end) = c.at.checked_add(c.len) else { return false };
        if c.len == 0 {
            return false;
        }
        if let Some((_, last)) = ends[..used].iter_mut().find(|(to, _)| *to == c.to) {
            if c.at < *last {
                return false;
            }
            *last = end;
        } else {
            if used == ends.len() {
                return false;
            }
            ends[used] = (c.to, end);
            used += 1;
        }
    }
    true
}

pub(super) fn prepare(n: usize, upload: impl Fn(usize) -> Upload) -> Plan {
    if linear(n, &upload) || (n >= 16 && interleaved(n, &upload)) {
        Plan::Direct(n)
    } else {
        Plan::Spans(copy_spans((0..n).map(|i| {
            let c = upload(i);
            (c.to, c.at, c.len)
        })))
    }
}

impl Plan {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Direct(n) => *n,
            Self::Spans(spans) => spans.len(),
        }
    }

    /// Emit (upload index, destination offset, source offset, length).
    pub(super) fn emit(
        &self,
        upload: impl Fn(usize) -> Upload,
        copy: impl FnMut(usize, u64, u64, u64),
    ) {
        self.emit_range(0..self.len(), upload, copy);
    }

    // Slice the resolved plan, never the original writes: the last write
    // to a byte must win even when it falls in a different command list.
    pub(super) fn emit_range(
        &self,
        range: std::ops::Range<usize>,
        upload: impl Fn(usize) -> Upload,
        copy: impl FnMut(usize, u64, u64, u64),
    ) {
        match self {
            Self::Direct(_) => emit(
                range.map(|i| (i, upload(i))),
                copy,
            ),
            Self::Spans(spans) => emit(
                spans[range].iter().map(|span| {
                    let mut c = upload(span.copy);
                    c.offset += span.from - c.at;
                    c.at = span.from;
                    c.len = span.to - span.from;
                    (span.copy, c)
                }),
                copy,
            ),
        }
    }
}

fn emit(
    mut uploads: impl Iterator<Item = (usize, Upload)>,
    mut copy: impl FnMut(usize, u64, u64, u64),
) {
    let Some((mut first, mut current)) = uploads.next() else { return };
    for (index, next) in uploads {
        if (current.to, current.from, current.class) == (next.to, next.from, next.class)
            && current.at.checked_add(current.len) == Some(next.at)
            && current.offset.checked_add(current.len) == Some(next.offset)
            && let Some(length) = current.len.checked_add(next.len)
        {
            current.len = length;
        } else {
            copy(first, current.at, current.offset, current.len);
            first = index;
            current = next;
        }
    }
    copy(first, current.at, current.offset, current.len);
}

// Bound command storage, not payload bytes. Large contiguous uploads
// still need only one CopyBufferRegion. No staging allocation for batches.
pub(super) const LIST_LIMIT: usize = 2048;
const MAX_RETRIES: usize = 6;

/// The callback must only return an error BEFORE ExecuteCommandLists.
/// A successful range has been issued and must never be submitted again.
pub(super) fn send_bounded(
    len: usize,
    mut submit: impl FnMut(std::ops::Range<usize>) -> windows::core::Result<()>,
    mut recover: impl FnMut(usize, usize) -> bool,
) -> windows::core::Result<()> {
    use windows::Win32::Foundation::E_OUTOFMEMORY;
    let mut first = 0;
    let mut limit = LIST_LIMIT;
    let mut retries = 0;
    let mut retried_single = false;
    while first < len {
        let count = (len - first).min(limit);
        match submit(first..first + count) {
            Ok(()) => {
                first += count;
                retried_single = false;
            }
            Err(e) => {
                if e.code() != E_OUTOFMEMORY || retries == MAX_RETRIES || retried_single {
                    return Err(e);
                }
                let smaller = count.div_ceil(2);
                if !recover(count, smaller) {
                    return Err(e);
                }
                retries += 1;
                retried_single = count == 1;
                limit = smaller;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    pub(super) static FAIL_CLOSE_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Inject at the exact pre-submit boundary without exhausting the test PC.
#[cfg(test)]
pub(super) fn test_close() -> windows::core::Result<()> {
    FAIL_CLOSE_AT.with(|left| {
        let n = left.get();
        left.set(n.saturating_sub(1));
        if n == 1 {
            return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_uploads_fold_only_matching_adjacent_ranges() {
        let info = |index| Upload {
            to: 0,
            from: 1,
            at: (index * 4) as u64,
            offset: (index * 4) as u64,
            len: 4,
            class: usize::from(index == 2),
        };
        let plan = prepare(3, info);
        assert!(matches!(plan, Plan::Direct(3)));
        let mut sent = Vec::new();
        plan.emit(info, |index, at, offset, len| sent.push((index, at, offset, len)));
        assert_eq!(sent, [(0, 0, 0, 8), (2, 8, 8, 4)]);
    }

    #[test]
    fn interleaved_uploads_need_disjoint_preordered_destinations() {
        let info = |index: usize| Upload {
            to: index % 2,
            from: 2,
            at: (index / 2 * 4) as u64,
            offset: (index * 4) as u64,
            len: 4,
            class: 0,
        };
        assert!(matches!(prepare(16, info), Plan::Direct(16)));
        let overlapping = |index| {
            let mut c = info(index);
            if index == 14 {
                c.at -= 2;
            }
            c
        };
        let plan = prepare(16, overlapping);
        assert!(matches!(plan, Plan::Spans(_)));
        let mut sent = Vec::new();
        plan.emit(overlapping, |index, at, offset, len| {
            if index == 12 || index == 14 {
                sent.push((index, at, offset, len));
            }
        });
        assert_eq!(sent, [(12, 24, 48, 2), (14, 26, 56, 4)]);
    }

    #[test]
    fn bounded_retry_never_replays_a_submitted_prefix() {
        use windows::Win32::Foundation::E_OUTOFMEMORY;
        let len = 3 * LIST_LIMIT + 7;
        let mut accepted = Vec::new();
        let mut attempts = 0;
        let mut reductions = Vec::new();
        send_bounded(
            len,
            |range| {
                assert!(range.len() <= LIST_LIMIT);
                attempts += 1;
                if attempts == 2 || attempts == 4 {
                    return Err(E_OUTOFMEMORY.into());
                }
                accepted.extend(range);
                Ok(())
            },
            |before, after| {
                reductions.push((before, after));
                true
            },
        ).unwrap();
        assert_eq!(reductions, [(2048, 1024), (1024, 512)]);
        assert!(accepted.into_iter().eq(0..len));
        send_bounded(0, |_| panic!(), |_, _| panic!()).unwrap();
    }

    #[test]
    fn bounded_retry_stops_on_persistent_pressure_device_loss_or_other_error() {
        use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
        for (len, code, healthy, limit) in [
            (1, E_OUTOFMEMORY, true, 2),
            (LIST_LIMIT, E_OUTOFMEMORY, true, MAX_RETRIES + 1),
            (LIST_LIMIT, E_OUTOFMEMORY, false, 1),
            (LIST_LIMIT, E_INVALIDARG, true, 1),
        ] {
            let mut attempts = 0;
            let failure = send_bounded(
                len,
                |_| {
                    attempts += 1;
                    Err(code.into())
                },
                |_, _| healthy,
            ).unwrap_err();
            assert_eq!(failure.code(), code);
            assert_eq!(attempts, limit);
        }
    }

    #[test]
    fn bounded_retry_keeps_overlap_resolution_and_source_offsets() {
        use windows::Win32::Foundation::E_OUTOFMEMORY;
        let n = LIST_LIMIT + 11;
        // An early full-width write is split by later one-byte edits.
        let upload = |i: usize| Upload {
            to: 1,
            from: 2,
            at: if i == 0 { 0 } else { (2 * i - 1) as u64 },
            offset: if i == 0 { 3 } else { (4 * n + i) as u64 },
            len: if i == 0 { 2 * n as u64 } else { 1 },
            class: 0,
        };
        let plan = prepare(n + 1, upload);
        assert!(matches!(plan, Plan::Spans(_)));
        let mut first = true;
        let mut sent = Vec::new();
        send_bounded(
            plan.len(),
            |range| {
                if first {
                    first = false;
                    return Err(E_OUTOFMEMORY.into());
                }
                plan.emit_range(range, upload, |_, at, source, size| {
                    assert_eq!(at as usize, sent.len());
                    sent.extend(source..source + size);
                });
                Ok(())
            },
            |_, _| true,
        ).unwrap();
        let expected = (0..2 * n).map(|i| {
            if i % 2 == 0 { i + 3 } else { 4 * n + i.div_ceil(2) }
        });
        assert!(sent.into_iter().eq(expected.map(|v| v as u64)));
    }
}
