//! Opt-in, thread-local exclusive stage profiling. No instrumentation in the
//! ordinary build. Times are diagnostics, not calibrated performance gates.
use serde::Serialize;
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

#[derive(Debug, Default, Clone, Serialize)]
pub struct StageStats {
    pub calls: u64,
    pub inclusive_ns: u128,
    pub exclusive_ns: u128,
}

#[derive(Default)]
struct State {
    active: bool,
    children: Vec<u128>,
    stages: BTreeMap<&'static str, StageStats>,
}

thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

pub struct Span {
    name: &'static str,
    start: Option<Instant>,
}

pub fn begin() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        assert!(!s.active);
        *s = State {
            active: true,
            ..State::default()
        };
    });
}

pub fn finish() -> BTreeMap<&'static str, StageStats> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        assert!(s.active && s.children.is_empty());
        s.active = false;
        std::mem::take(&mut s.stages)
    })
}

pub fn span(name: &'static str) -> Span {
    let start = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.active {
            s.children.push(0);
            Some(Instant::now())
        } else {
            None
        }
    });
    Span { name, start }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(start) = self.start else {
            return;
        };
        let elapsed = start.elapsed().as_nanos();
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let nested = s.children.pop().expect("balanced profile spans");
            if let Some(parent) = s.children.last_mut() {
                *parent += elapsed;
            }
            let stat = s.stages.entry(self.name).or_default();
            stat.calls += 1;
            stat.inclusive_ns += elapsed;
            stat.exclusive_ns += elapsed.saturating_sub(nested);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_spans_account_without_double_counting() {
        begin();
        {
            let _root = span("root");
            {
                let _child = span("child");
                std::hint::black_box(1);
            }
        }
        let stats = finish();
        assert_eq!(stats["root"].calls, 1);
        assert_eq!(stats["child"].calls, 1);
        assert_eq!(
            stats["root"].inclusive_ns,
            stats["root"].exclusive_ns + stats["child"].inclusive_ns
        );
    }
}
