//! "Did you mean ...?" suggestions: a port of Python's `difflib.get_close_matches(n=1, cutoff=0.7)`.
//!
//! The prototype uses `difflib`, so the Rust compiler must pick the same suggestion for the same
//! typo. That means reproducing `SequenceMatcher.ratio()` exactly, including how it breaks ties
//! between equally long common blocks. The helper below follows `difflib.py` line by line (without
//! the "junk" and "autojunk" features, which only matter for sequences of 200 or more characters).

use std::collections::HashMap;

/// The longest matching block of `a[alo..ahi]` and `b[blo..bhi]`: (i, j, k) with `a[i..i+k] ==
/// b[j..j+k]`, longest first, then earliest in `a`, then earliest in `b`.
fn find_longest_match(
    a: &[char],
    b2j: &HashMap<char, Vec<usize>>,
    (alo, ahi, blo, bhi): (usize, usize, usize, usize),
) -> (usize, usize, usize) {
    let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
    // `j2len[j]` is the length of the longest match ending at a[i-1] and b[j].
    let mut j2len: HashMap<usize, usize> = HashMap::new();
    for (i, ch) in a.iter().enumerate().take(ahi).skip(alo) {
        let mut newj2len: HashMap<usize, usize> = HashMap::new();
        if let Some(js) = b2j.get(ch) {
            for &j in js {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = j2len.get(&j.wrapping_sub(1)).copied().unwrap_or(0) + 1;
                newj2len.insert(j, k);
                if k > bestsize {
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                    bestsize = k;
                }
            }
        }
        j2len = newj2len;
    }
    (besti, bestj, bestsize)
}

/// The total size of all matching blocks (what `SequenceMatcher.get_matching_blocks` adds up).
fn matching_size(a: &[char], b: &[char]) -> usize {
    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, c) in b.iter().enumerate() {
        b2j.entry(*c).or_default().push(j);
    }
    let mut total = 0;
    let mut queue = vec![(0, a.len(), 0, b.len())];
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = find_longest_match(a, &b2j, (alo, ahi, blo, bhi));
        if k > 0 {
            total += k;
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    total
}

/// `SequenceMatcher(None, a, b).ratio()`: 2 * matches / (len(a) + len(b)).
pub fn ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let length = a.len() + b.len();
    if length == 0 {
        return 1.0;
    }
    2.0 * matching_size(&a, &b) as f64 / length as f64
}

/// The one candidate that is clearly close to `name`, for "did you mean" help. Like
/// `get_close_matches(name, candidates, n=1, cutoff=0.7)`: the best ratio wins, and equal ratios
/// are broken in favour of the larger string.
pub fn suggest<S: AsRef<str>>(name: &str, candidates: &[S]) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for c in candidates {
        let c = c.as_ref();
        // `ratio` is asymmetric in tie-breaking, so match Python's argument order: a = candidate,
        // b = the word being corrected.
        let score = ratio(c, name);
        if score < 0.7 {
            continue;
        }
        best = match best {
            Some((s, t)) if (s, t) >= (score, c) => Some((s, t)),
            _ => Some((score, c)),
        };
    }
    best.map(|(_, c)| c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_matches_python_difflib() {
        // Values computed with difflib.SequenceMatcher(None, a, b).ratio().
        assert!((ratio("total", "totl") - 8.0 / 9.0).abs() < 1e-12);
        assert!((ratio("abcd", "bcde") - 0.75).abs() < 1e-12);
        assert_eq!(ratio("", ""), 1.0);
        assert_eq!(ratio("a", "b"), 0.0);
        assert!((ratio("norm2", "norm") - 8.0 / 9.0).abs() < 1e-12);
    }

    #[test]
    fn suggests_only_close_names() {
        assert_eq!(
            suggest("totl", &["total", "count"]),
            Some("total".to_string())
        );
        assert_eq!(suggest("zzz", &["total", "count"]), None);
        assert_eq!(suggest("x", &[] as &[&str]), None);
        // "aa1" is too far away; "ab1" is close.
        assert_eq!(suggest("ab", &["aa1", "ab1"]), Some("ab1".to_string()));
        // Equal scores: the larger string wins, like Python's `nlargest` on (score, string).
        assert_eq!(suggest("ab", &["abc", "abd"]), Some("abd".to_string()));
        assert_eq!(suggest("ab", &["abd", "abc"]), Some("abd".to_string()));
    }
}
