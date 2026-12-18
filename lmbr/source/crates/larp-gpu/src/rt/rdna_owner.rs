// SPDX-License-Identifier: GPL-3.0-or-later
//! Explicit TLAS reads on Radeon. Inspired by the Jjamppong 214 owner check
//! and its unbuilt-view rule (VODKA / SousaTrashBin 747eec1). The LMB map
//! publishes provisional records, not a list of submitted generations.
//! Do not wait for a writer on another recording thread.
use super::{
    Arc, AtomicU64, Holds, HostList, LiveRanges, OnceLock, Ordering, Span, Structure, blocks,
};

fn requested(amd: bool, setting: Option<&str>) -> bool {
    amd && setting == Some("1")
}

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = requested(
            larp_shader::emit::host_is_amd() && !crate::host::on_wine(),
            std::env::var("JJAM_RDNA_RT_OWNER").ok().as_deref(),
        );
        if on {
            tracing::info!("RDNA TLAS owner check enabled");
        }
        on
    })
}

// This record never owns another generation. A long chain of unsubmitted
// writers can only carry one older set of owners, and only while all agree
// on both the underlying resource and the identity of its instance array.
pub(super) struct Previous {
    generation: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<Holds>>,
    ranges: Option<Arc<LiveRanges>>,
}

impl Previous {
    fn hold(&self, list: &HostList) {
        super::keep_span(list, &self.span);
        if let Some(holds) = &self.holds {
            super::keep_holds(list, holds);
        }
        if let Some(ranges) = &self.ranges {
            list.hold(Box::new(ranges.clone()));
        }
    }
}

pub(super) struct Writer {
    list: u64,
    previous: Option<Arc<Previous>>,
}

pub(super) fn record(list: u64, prior: Option<&Structure>, s: &Structure) -> Option<Box<Writer>> {
    if !s.top || !enabled() {
        return None;
    }
    let previous = prior
        .filter(|p| {
            p.top
                && p.gpu == s.gpu
                && p.resource == s.resource
                && p.range.as_ref().map(|r| Arc::as_ptr(&r.0))
                    == s.range.as_ref().map(|r| Arc::as_ptr(&r.0))
        })
        .and_then(|prior| {
            if prior.submitted.load(Ordering::Acquire) {
                Some(Arc::new(Previous {
                    generation: prior.struct_gen,
                    span: prior.span.clone(),
                    holds: prior.holds.clone(),
                    ranges: prior.ranges.clone(),
                }))
            } else {
                prior.writer.as_ref()?.previous.clone()
            }
        });
    Some(Box::new(Writer { list, previous }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Ordered,
    Local,
    Previous,
    Pending,
    Unbuilt,
}

fn choose(submitted: bool, writer: Option<u64>, reader: u64, previous: bool) -> Source {
    if submitted {
        Source::Ordered
    } else if writer == Some(reader) && reader != 0 {
        Source::Local
    } else if previous {
        Source::Previous
    } else {
        Source::Pending
    }
}

static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static CLUSTER: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

// Reads, not completed GPU work. Count excluded views even when their
// cumulative count is between two of the sampled, power-of-two messages.
pub(crate) fn report() {
    if !enabled() {
        return;
    }
    let count = |kind: Source| COUNTS[kind as usize].load(Ordering::Relaxed);
    let focus = |kind: Source| CLUSTER[kind as usize].load(Ordering::Relaxed);
    tracing::info!(
        ordered = count(Source::Ordered),
        local = count(Source::Local),
        previous = count(Source::Previous),
        pending = count(Source::Pending),
        unbuilt = count(Source::Unbuilt),
        cluster_ordered = focus(Source::Ordered),
        cluster_previous = focus(Source::Previous),
        cluster_pending = focus(Source::Pending),
        cluster_unbuilt = focus(Source::Unbuilt),
        "RDNA TLAS totals"
    );
}

fn trace(
    source: Source,
    list: &HostList,
    hash: &str,
    view: u32,
    writer: Option<u64>,
    generation: u64,
) {
    let i = source as usize;
    let total = COUNTS[i].fetch_add(1, Ordering::Relaxed) + 1;
    let focus = matches!(
        hash,
        "6d7fe7745ab9c6d8" | "3592426e3e9142d8" | "f22a76fcb967ee59"
    );
    let sample = if focus {
        CLUSTER[i].fetch_add(1, Ordering::Relaxed) + 1
    } else {
        total
    };
    if sample <= 12 || sample.is_power_of_two() {
        tracing::info!(
            ?source,
            reader = list.id(),
            ?writer,
            generation,
            hash,
            view,
            total,
            focus,
            sample,
            "RDNA TLAS view"
        );
    }
}

// For in-place rebuilds the SRV and array binding are identical. Keep the
// old generation's backing too, in case the reader runs before the writer.
pub(super) fn admit(s: &Structure, list: &HostList, hash: &str, view: u32) -> bool {
    let writer = s.writer.as_ref().map(|w| w.list);
    let prior = s.writer.as_ref().and_then(|w| w.previous.as_ref());
    let source = choose(
        s.submitted.load(Ordering::Acquire),
        writer,
        list.id(),
        prior.is_some(),
    );
    let mut generation = s.struct_gen;
    if let (Source::Previous, Some(p)) = (source, prior) {
        generation = p.generation;
        p.hold(list);
    }
    trace(source, list, hash, view, writer, generation);
    source != Source::Pending
}

fn inside(address: u64, block: Option<(u64, u64)>) -> bool {
    address != 0
        && block.is_some_and(|(base, size)| address.checked_sub(base).is_some_and(|n| n < size))
}

// Only title-allocated structure memory with no top level is a failed
// lookup. Absent and optional unbound views keep the empty TLAS.
pub(super) fn unbuilt(title: Option<u64>, list: &HostList, hash: &str, view: u32) -> bool {
    let Some(t) = title.filter(|t| *t != 0) else {
        return false;
    };
    let block = blocks()
        .by_gpu
        .range(..=t)
        .next_back()
        .map(|(&base, b)| (base, b.width));
    if !inside(t, block) {
        return false;
    }
    trace(Source::Unbuilt, list, hash, view, None, 0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rdna_owner_requires_amd_and_explicit_opt_in() {
        assert!(requested(true, Some("1")));
        for setting in [None, Some("0"), Some("on"), Some("1 ")] {
            assert!(!requested(true, setting));
        }
        assert!(!requested(false, Some("1")));
    }
    #[test]
    fn rdna_foreign_writes_require_a_compatible_submitted_binding() {
        assert_eq!(choose(false, Some(10), 12, false), Source::Pending);
        assert_eq!(choose(false, Some(10), 12, true), Source::Previous);
        assert_eq!(choose(false, Some(10), 10, false), Source::Local);
        assert_eq!(choose(true, Some(10), 12, false), Source::Ordered);
        assert_eq!(choose(true, None, 12, false), Source::Ordered);
        assert_eq!(choose(false, None, 12, false), Source::Pending);
        assert_eq!(choose(false, Some(0), 0, false), Source::Pending);
    }
    #[test]
    fn rdna_unbuilt_guard_does_not_turn_optional_slots_into_draw_drops() {
        let block = Some((32, 16));
        assert!(inside(32, block) && inside(47, block));
        assert!(!inside(31, block) && !inside(48, block));
        assert!(!inside(0, Some((0, 1))) && !inside(1, None));
        assert!(inside(u64::MAX, Some((u64::MAX - 1, 2))));
    }
}
