// Text positions count Unicode scalar values. A paragraph terminator
// occupies one position; siblings in another cell/story are independent.
use super::*;
pub type Span = (usize, usize, usize);
pub const BAD: &str = "변경 범위와 문단 구조가 맞지 않습니다.";
pub fn mask(n: usize, ranges: &[Span], hide: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut edges = vec![0i64; n + 1];
    for &(a, b, i) in ranges {
        if hide(i) {
            edges[a] += 1;
            edges[b] -= 1
        }
    }
    let mut depth = 0;
    edges
        .into_iter()
        .take(n)
        .map(|v| {
            depth += v;
            depth > 0
        })
        .collect()
}
pub struct Edit {
    pub text: Vec<char>,
    pub hidden: Vec<bool>,
    pub ranges: Vec<Span>,
}
pub fn edit(
    mut chars: Vec<char>,
    mut ranges: Vec<Span>,
    mut hidden: Vec<bool>,
    after: &str,
    mut next: impl FnMut(bool) -> usize,
) -> Edit {
    let visible: Vec<_> = (0..chars.len()).filter(|&i| !hidden[i]).collect();
    let before: String = visible.iter().map(|&i| chars[i]).collect();
    let (start, end, deleted) = diff(&before, after);
    let stop = start + deleted.chars().count();
    let from = visible.get(start).copied().unwrap_or(chars.len());
    let at = if stop == start {
        from
    } else {
        visible[stop - 1] + 1
    };
    let len = end - start;
    if len > 0 {
        for (l, r, _) in &mut ranges {
            if *l >= at {
                *l += len
            }
            if *r > at || (*r == at && at > from && *l <= from) {
                *r += len
            }
        }
        ranges.push((at, at + len, next(false)));
        chars.splice(at..at, after.chars().skip(start).take(len));
        hidden.splice(at..at, std::iter::repeat_n(false, len));
    }
    if from < at {
        ranges.push((from, at, next(true)));
        hidden[from..at].fill(true)
    }
    Edit {
        text: chars,
        hidden,
        ranges,
    }
}
impl Edit {
    // Split spans at paragraph ends. The linked pieces retain one change ID.
    pub fn pieces(&self) -> Result<Vec<Vec<Span>>> {
        let mut starts = vec![0];
        starts.extend(
            self.text
                .iter()
                .enumerate()
                .filter_map(|(i, &v)| (v == '\n').then_some(i + 1)),
        );
        let mut out = vec![vec![]; starts.len()];
        let mut budget = 1_000_000;
        for &(l, r, id) in &self.ranges {
            if l >= r || r > self.text.len() {
                return Err(BAD.into());
            }
            let mut i = starts.partition_point(|&v| v <= l) - 1;
            while i < starts.len() && starts[i] < r {
                if budget == 0 {
                    return Err(BAD.into());
                }
                budget -= 1;
                out[i].push((
                    l.saturating_sub(starts[i]),
                    r.min(*starts.get(i + 1).unwrap_or(&r)) - starts[i],
                    id,
                ));
                i += 1;
            }
        }
        Ok(out)
    }
}
