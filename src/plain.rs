//! What went wrong, in words for somebody who is new to computers.
//!
//! The exact error is kept where it helps: in the log, in a run's own record and in what the leader is told.
use crate::harness::SILENT;

/// Why a run did not get its work done, to follow the word "vì".
pub fn run(why: &str) -> &'static str {
    let has = |words: &[&str]| words.iter().any(|w| why.contains(w));
    if has(&["without a report", "without a trace"]) {
        tr!("the agent stopped without reporting a result")
    } else if has(&[SILENT]) {
        tr!("the agent was silent for too long")
    } else if why.starts_with("stopped after") {
        tr!("this task took longer than allowed")
    } else if has(&["declined the request"]) {
        tr!("the AI refused this request")
    } else if has(&["No space left", "os error 28", "os error 112"]) {
        tr!("the disk is full")
    } else if has(&["ENOTFOUND", "ECONNREFUSED", "ETIMEDOUT", "ECONNRESET", "EAI_AGAIN", "fetch failed", "Connection error", "error sending request"])
    {
        tr!("the network cannot be reached")
    } else {
        tr!("the AI program had an error")
    }
}

/// An error on its way to the page or the terminal. Only what a person can act on is said in other words.
pub fn error(e: &anyhow::Error) -> String {
    use ureq::Error as U;
    for c in e.chain() {
        let said = match c.downcast_ref::<U>() {
            Some(U::StatusCode(n @ (403 | 429 | 500..))) => tr!("The page is busy or refused (code {0}). Please try again in a few minutes.", n),
            Some(U::HostNotFound | U::ConnectionFailed | U::Timeout(_)) => OFFLINE.into(),
            Some(U::Io(i)) if i.kind() != std::io::ErrorKind::StorageFull => OFFLINE.into(),
            _ => match c.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
                Some(std::io::ErrorKind::StorageFull) => tr!("The disk is full. Delete files you do not need and try again.").into(),
                _ => continue,
            },
        };
        return said;
    }
    format!("{e:#}")
}
pub const OFFLINE: &str = tr!("This computer cannot reach the network. Check the Internet connection and try again.");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::local;
    use anyhow::{Context, anyhow};

    #[test]
    fn errors_a_person_can_act_on() {
        let refused = ureq::get("http://127.0.0.1:1/x").call().map(drop).context("tải http://127.0.0.1:1/x").unwrap_err();
        assert_eq!(error(&refused), OFFLINE);
        let gone = ureq::get("http://nowhere.invalid/x").call().map(drop).context("tải").unwrap_err();
        assert_eq!(error(&gone), OFFLINE);
        assert!(error(&anyhow!(ureq::Error::StatusCode(503)).context("tải")).contains("503"));
        assert!(error(&anyhow!(ureq::Error::StatusCode(404)).context("tải x")).starts_with("tải x"), "a wrong address is not a busy page");
        assert!(local(&error(&anyhow!(std::io::Error::from(std::io::ErrorKind::StorageFull)).context("ghi"))).starts_with("Ổ đĩa đã đầy"));
        assert_eq!(error(&anyhow!("tên đã có")), "tên đã có");
    }

    #[test]
    fn no_run_ends_in_technical_words() {
        for (why, said) in [
            ("the agent ended without a report", "chưa báo kết quả"),
            ("no sign of life for 10 minutes", "im lặng quá lâu"),
            ("stopped after 90 minutes", "lâu hơn"),
            ("the agent exited during session/prompt\nError: connect ECONNREFUSED 1.2.3.4", "mạng"),
            ("the agent exited during session/prompt", "gặp lỗi"),
        ] {
            assert!(local(run(why)).contains(said), "{why}");
        }
    }
}
