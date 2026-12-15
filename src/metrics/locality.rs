//! Lexical distance between the first and last read of each local.
use crate::ir::Function;

pub fn mean_var_usage_span(f: &Function) -> Option<f64> {
    UsageSpans::measure(f).mean()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct UsageSpans {
    lines: usize,
    locals: usize,
}

impl UsageSpans {
    pub fn mean(self) -> Option<f64> {
        super::ratio(self.lines, self.locals)
    }

    pub fn measure(f: &Function) -> Self {
        let Some(cfg) = &f.cfg else {
            return Self::default();
        };
        let mut spans = vec![(usize::MAX, 0); cfg.locals.len()];
        cfg.visit_reachable(|_, node| {
            for (&id, &line) in node.uses.iter().zip(&node.use_lines) {
                let (first, last) = &mut spans[id];
                *first = (*first).min(line);
                *last = (*last).max(line);
            }
        });
        let mut result = Self::default();
        for (first, last) in spans {
            if first <= last {
                result.locals += 1;
                result.lines += last - first;
            }
        }
        result
    }
}

impl std::iter::Sum for UsageSpans {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), |a, b| Self {
            lines: a.lines + b.lines,
            locals: a.locals + b.locals,
        })
    }
}
