pub fn unified_diff(before: &str, after: &str, fromfile: &str, tofile: &str) -> String {
    const CONTEXT: usize = 3;
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let ops = lcs_ops(&a, &b);
    let mut out = String::new();
    out.push_str(&format!("--- {fromfile}\n+++ {tofile}\n"));

    let change_idx: Vec<usize> = (0..ops.len()).filter(|&i| ops[i] != Op::Equal).collect();
    if change_idx.is_empty() {
        return out;
    }

    let mut groups: Vec<(usize, usize)> = Vec::new();
    let (mut start, mut last) = (change_idx[0], change_idx[0]);
    for &c in &change_idx[1..] {
        if c - last <= 2 * CONTEXT {
            last = c;
        } else {
            groups.push((start, last));
            start = c;
            last = c;
        }
    }
    groups.push((start, last));

    let mut ai = 0usize;
    let mut bi = 0usize;
    for (first_change, last_change) in groups {
        let hunk_start = first_change.saturating_sub(CONTEXT);
        let hunk_end = (last_change + CONTEXT + 1).min(ops.len());
        for _ in ai..hunk_start {
            ai += 1;
            bi += 1;
        }
        let mut a_count = 0usize;
        let mut b_count = 0usize;
        let mut lines = String::new();
        for k in hunk_start..hunk_end {
            match ops[k] {
                Op::Equal => {
                    lines.push_str(&format!(" {}\n", a[ai]));
                    ai += 1;
                    bi += 1;
                    a_count += 1;
                    b_count += 1;
                }
                Op::Delete => {
                    lines.push_str(&format!("-{}\n", a[ai]));
                    ai += 1;
                    a_count += 1;
                }
                Op::Insert => {
                    lines.push_str(&format!("+{}\n", b[bi]));
                    bi += 1;
                    b_count += 1;
                }
            }
        }
        out.push_str(&format!("@@ -{},{} +{},{} @@\n", hunk_start + 1, a_count, hunk_start + 1, b_count));
        out.push_str(&lines);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert,
}

fn lcs_ops(a: &[&str], b: &[&str]) -> Vec<Op> {
    let n = a.len();
    let m = b.len();
    if n * m > 4_000_000 {
        let mut ops = Vec::new();
        for line in a {
            ops.push(Op::Delete);
            let _ = line;
        }
        for _ in b {
            ops.push(Op::Insert);
        }
        return ops;
    }
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(Op::Equal);
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            ops.push(Op::Delete);
            i += 1;
        } else {
            ops.push(Op::Insert);
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Delete);
        i += 1;
    }
    while j < m {
        ops.push(Op::Insert);
        j += 1;
    }
    ops
}

pub fn apply_patch(before: &str, patch: &str) -> Option<String> {
    let src: Vec<&str> = before.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut si = 0usize;
    for line in patch.lines() {
        if line.starts_with("@@") || line.starts_with("---") || line.starts_with("+++") {
            continue;
        }
        if let Some(rest) = line.strip_prefix(' ') {
            if si >= src.len() || src[si] != rest {
                return None;
            }
            out.push(rest.to_string());
            si += 1;
        } else if let Some(rest) = line.strip_prefix('-') {
            if si >= src.len() || src[si] != rest {
                return None;
            }
            si += 1;
        } else if let Some(rest) = line.strip_prefix('+') {
            out.push(rest.to_string());
        }
    }
    while si < src.len() {
        out.push(src[si].to_string());
        si += 1;
    }
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_simple_change() {
        let d = unified_diff("a\nb\nc\n", "a\nx\nc\n", "f.txt", "f.txt");
        assert!(d.contains("--- f.txt"));
        assert!(d.contains("+++ f.txt"));
        assert!(d.contains("-b"));
        assert!(d.contains("+x"));
        assert!(d.contains(" a"));
    }

    #[test]
    fn diff_empty_before() {
        let d = unified_diff("", "hello\n", "f", "f");
        assert!(d.contains("+hello"));
    }

    #[test]
    fn roundtrip_apply() {
        let before = "line1\nline2\nline3\nline4\n";
        let after = "line1\nchanged\nline3\nline4\nline5\n";
        let patch = unified_diff(before, after, "a/f", "b/f");
        let applied = apply_patch(before, &patch).expect("patch applies");
        assert_eq!(applied, after.trim_end_matches('\n'));
    }
}
