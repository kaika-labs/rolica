//! Reading what a project check printed: the end of it for people, and which failures it
//! names, so that a check that was red before the team came can still show new trouble.
use anyhow::{Context, Result};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, process::ExitStatus, sync::LazyLock, time::Duration};
use tokio::{io::AsyncReadExt, process::Child, time::Instant};

const KEEP: usize = 64 << 10;
const LONGEST: usize = 2000;
/// With more than this, comparing says little.
const MOST: usize = 2000;

/// Lines that report a failure, by a short hash of what stays the same from run to run.
pub type Failures = BTreeMap<u32, String>;

/// What a command prints, as it comes in.
#[derive(Default)]
pub struct Output {
    text: Vec<u8>,
    line: Vec<u8>,
    failures: Failures,
    /// Differs from run to run, so it is left out of comparisons.
    mark: String,
}

impl Output {
    pub fn new(mark: &str) -> Self {
        Output { mark: mark.into(), ..Default::default() }
    }

    pub fn feed(&mut self, chunk: &[u8]) {
        self.text.extend(chunk);
        if self.text.len() > 2 * KEEP {
            self.text.drain(..self.text.len() - KEEP);
        }
        // Most output reports no failure; that is seen at once for the whole piece. Only the line
        // it completes and the one it leaves open need a look then.
        let mut rest = chunk;
        if !hint(chunk) {
            let ends = (chunk.iter().position(|b| *b == b'\n'), chunk.iter().rposition(|b| *b == b'\n'));
            if let (Some(first), Some(last)) = ends {
                self.add(&chunk[..=first]);
                rest = &chunk[last + 1..];
            }
        }
        self.add(rest);
    }

    fn add(&mut self, piece: &[u8]) {
        for part in piece.split_inclusive(|b| *b == b'\n') {
            let room = LONGEST.saturating_sub(self.line.len());
            self.line.extend(&part[..part.len().min(room)]);
            if part.ends_with(b"\n") {
                self.end_line();
            }
        }
    }

    fn end_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        if self.failures.len() <= MOST
            && hint(&line)
            && let Some((key, shown)) = failure(&String::from_utf8_lossy(&line), &self.mark)
        {
            self.failures.entry(key).or_insert(shown);
        }
    }

    /// The end of the output, and the failures in all of it (none when there are too many to compare).
    pub fn finish(mut self) -> (String, Failures) {
        self.end_line();
        if self.failures.len() > MOST {
            self.failures.clear();
        }
        (tail(&String::from_utf8_lossy(&self.text), 6000), self.failures)
    }
}

/// Quick test for anything that `failure` could accept.
fn hint(b: &[u8]) -> bool {
    static HINT: LazyLock<regex::bytes::Regex> =
        LazyLock::new(|| regex::bytes::Regex::new(r"(?i)fail|error|panicked|not ok|exception|[✗✘✕✖×]").unwrap());
    HINT.is_match(b)
}

/// Whether a line reports a failure, and what identifies it: no times, counts, positions or addresses.
fn failure(line: &str, mark: &str) -> Option<(u32, String)> {
    static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
    static BAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(fail(s|ed|ure|ures|ing)?|errors?|panicked|not ok|\w*(error|exception))\b|[✗✘✕✖×]").unwrap());
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"/tmp/\S+|\b0x[0-9a-fA-F]+|\b[0-9a-f]{8,}\b|\b\d+([.,:]\d+)*\s?(ms|µs|us|ns|s|secs?|seconds?|m|min)\b|\b\d{1,2}:\d\d(:\d\d)?\b")
            .unwrap()
    });
    // A number in brackets or in a name tells one test from another; other numbers are counts or places.
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^\w\[.-])\d+([.,]\d+)*\b").unwrap());
    let line = COLOR.replace_all(line.trim(), "");
    if !BAD.is_match(&line) {
        return None;
    }
    let same = if mark.is_empty() { line.to_string() } else { line.replace(mark, "") };
    let same = NOISE.replace_all(&same, "#");
    let same = NUMBER.replace_all(&same, "$1#");
    let same = same.split_whitespace().collect::<Vec<_>>().join(" ");
    let h = Sha256::digest(same.as_bytes());
    Some((u32::from_be_bytes([h[0], h[1], h[2], h[3]]), line.chars().take(300).collect()))
}

/// How a check that was failing before fails now.
#[derive(Debug, PartialEq)]
pub enum Change {
    Same,
    /// Everything that failed before still does, and this came on top.
    Worse(Vec<String>),
    /// Other failures than before, or none that could be compared. Somebody has to look.
    Unclear(Vec<String>),
}

pub fn compare(before: &[u32], after: &Failures) -> Change {
    let new: Vec<String> = after.iter().filter(|(k, _)| !before.contains(k)).map(|(_, l)| l.clone()).collect();
    if before.is_empty() || after.is_empty() {
        return Change::Unclear(vec![]);
    }
    if new.is_empty() {
        Change::Same
    } else if before.iter().all(|k| after.contains_key(k)) {
        Change::Worse(new)
    } else {
        Change::Unclear(new)
    }
}

/// Wait for a command. It may print without end, and it may leave something running in the
/// background that keeps the pipe open.
pub async fn listen(child: &mut Child, to: &mut Output) -> Result<ExitStatus> {
    let mut out = child.stdout.take().context("no output")?;
    let mut chunk = [0; 16 << 10];
    let (mut open, mut ended) = (true, None);
    loop {
        let grace = async {
            match ended {
                Some((_, at)) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            r = out.read(&mut chunk), if open => match r {
                Ok(n) if n > 0 => to.feed(&chunk[..n]),
                _ => open = false,
            },
            s = child.wait(), if ended.is_none() => ended = Some((s?, Instant::now() + Duration::from_secs(1))),
            _ = grace => open = false,
        }
        if let (false, Some((status, _))) = (open, ended) {
            return Ok(status);
        }
    }
}

fn tail(s: &str, max: usize) -> String {
    let s = s.trim_end();
    if s.len() <= max {
        return s.into();
    }
    let start = s.char_indices().map(|(i, _)| i).find(|i| *i >= s.len() - max).unwrap_or(0);
    format!("…\n{}", &s[start..])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(s: &str) -> Failures {
        let mut o = Output::new("run_1-sh-ab");
        // In small pieces, as a pipe may deliver it.
        s.as_bytes().chunks(7).for_each(|c| o.feed(c));
        o.finish().1
    }
    fn change(before: &str, after: &str) -> Change {
        compare(&read(before).into_keys().collect::<Vec<_>>(), &read(after))
    }
    #[test]
    fn the_same_failure_twice_is_not_new() {
        for (a, b) in [
            (
                "FAIL: test_a (t.A.test_a)\nRan 3 tests in 0.001s\nFAILED (failures=1)",
                "FAIL: test_a (t.A.test_a)\nRan 9 tests in 1.2s\nFAILED (failures=1)",
            ),
            ("thread 'x' (738435) panicked at src/a.rs:12:5:", "thread 'x' (99) panicked at src/a.rs:80:5:"),
            ("--- FAIL: TestX (0.00s)\nFAIL\texample.com/x\t0.003s", "--- FAIL: TestX (1.20s)\nFAIL\texample.com/x\t1.4s"),
            ("\x1b[31m✕ adds (5 ms)\x1b[0m", "✕ adds (12 ms)"),
            ("not ok 3 - adds", "not ok 4 - adds"),
            ("error: open /tmp/a1/x at 0x7ffe12", "error: open /tmp/b2/x at 0x7ffe99"),
            ("test result: FAILED. 21 passed; 1 failed; finished in 53.39s", "test result: FAILED. 25 passed; 1 failed; finished in 3s"),
            ("a.py:12: TypeError: no", "a.py:14: TypeError: no"),
        ] {
            assert!(!read(a).is_empty(), "{a}");
            assert_eq!(change(a, b), Change::Same, "{a}");
        }
    }
    #[test]
    fn another_failure_is_new() {
        for (a, b) in [
            ("FAIL: test_1 (t.A)", "FAIL: test_1 (t.A)\nFAIL: test_2 (t.A)"),
            ("FAILED t.py::test_x[1]", "FAILED t.py::test_x[1]\nFAILED t.py::test_x[2]"),
            ("test a ... FAILED", "test a ... FAILED\ntest b ... FAILED"),
        ] {
            assert_eq!(change(a, b), Change::Worse(vec![b.lines().last().unwrap().into()]), "{a}");
        }
        assert!(read("all good\n12 passed").is_empty());
    }
    #[test]
    fn what_cannot_be_told_is_said() {
        assert_eq!(change("error: cannot build", "FAIL: test_a"), Change::Unclear(vec!["FAIL: test_a".into()]));
        assert_eq!(change("no luck", "no luck"), Change::Unclear(vec![]));
        assert_eq!(change("FAIL: test_a", "Killed"), Change::Unclear(vec![]));
    }
    #[test]
    fn found_wherever_the_pieces_break() {
        let s = "fine\nfine\nFAIL: a\nfine\n\x1b[31mFAIL\x1b[0m b\nfine\n✗ c\nfine\nfine ERROR";
        for n in 1..=s.len() {
            let mut o = Output::new("");
            s.as_bytes().chunks(n).for_each(|c| o.feed(c));
            assert_eq!(o.finish().1.len(), 4, "{n}");
        }
    }
    #[test]
    fn endless_output_stays_small() {
        let mut o = Output::new("");
        for i in 0..200_000 {
            o.feed(format!("test t_{i} ... FAILED\n").as_bytes());
        }
        assert!(o.text.len() <= 2 * KEEP && o.failures.len() <= MOST + 1);
        let (text, failures) = o.finish();
        assert!(text.len() < 6100 && failures.is_empty());
    }
}
