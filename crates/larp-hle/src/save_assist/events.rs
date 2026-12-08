//! The launcher's events (`LARP_EVENTS_FILE`): one JSON object a line,
//! UTF-8, appended and flushed to disk line by line, as the contract says
//! (`docs/sauvegardes.md`). A thread of its own writes them, so no caller
//! (the title saving, the input poll) waits on the disk; a line that cannot
//! be written is dropped, and the game goes on.

use std::io::Write as _;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A field's value.
pub(super) enum Field<'a> {
    Text(&'a str),
    Number(u64),
}

enum Message {
    Line(String),
    /// Answered once every line sent before it is written (or dropped).
    Flush(SyncSender<()>),
}

/// The writer's end, made with its thread at the first event; `None` without
/// a file or when no thread could start.
static SENDER: OnceLock<Option<Sender<Message>>> = OnceLock::new();

fn sender() -> Option<&'static Sender<Message>> {
    SENDER
        .get_or_init(|| {
            let path = super::events_path()?;
            let (sender, receiver) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("save assist: events".to_owned())
                .spawn(move || write_lines(&path, receiver));
            match spawned {
                Ok(_) => Some(sender),
                Err(e) => {
                    tracing::warn!(error = %e, "save assist: no thread for the events file; no event is written");
                    None
                }
            }
        })
        .as_ref()
}

fn write_lines(path: &Path, receiver: Receiver<Message>) {
    larp_tracy::thread_name("save assist: events");
    let mut file: Option<std::fs::File> = None;
    let mut warned = false;
    for message in receiver {
        let line = match message {
            Message::Line(line) => line,
            Message::Flush(done) => {
                let _ = done.send(());
                continue;
            }
        };
        if file.is_none() {
            file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
        }
        let written = match file.as_mut() {
            Some(f) => f.write_all(line.as_bytes()).and_then(|()| f.sync_data()),
            None => Err(std::io::Error::other("not opened")),
        };
        if let Err(e) = written {
            // Opened again for the next line (a launcher that moved it, a disk back).
            file = None;
            if !std::mem::replace(&mut warned, true) {
                tracing::warn!(path = %path.display(), error = %e, "save assist: an event was not written (later ones are tried)");
            }
        }
    }
}

/// Appends the event `kind` with its `fields` (after `t` and `type`).
pub(super) fn emit(kind: &str, fields: &[(&str, Field<'_>)]) {
    if let Some(sender) = sender() {
        let _ = sender.send(Message::Line(line(SystemTime::now(), kind, fields)));
    }
}

/// [`emit`], then waits, `wait` at most, until it is on disk: the process
/// is about to end.
pub(super) fn emit_and_wait(kind: &str, fields: &[(&str, Field<'_>)], wait: Duration) {
    let Some(sender) = sender() else { return };
    let (done, written) = std::sync::mpsc::sync_channel(1);
    if sender.send(Message::Line(line(SystemTime::now(), kind, fields))).is_ok()
        && sender.send(Message::Flush(done)).is_ok()
    {
        let _ = written.recv_timeout(wait);
    }
}

/// The line of an event at `at`, with its newline.
fn line(at: SystemTime, kind: &str, fields: &[(&str, Field<'_>)]) -> String {
    let mut out = format!("{{\"t\":{},\"type\":{}", json(&iso_utc(at)), json(kind));
    for (key, value) in fields {
        out.push(',');
        out.push_str(&json(key));
        out.push(':');
        match value {
            Field::Text(text) => out.push_str(&json(text)),
            Field::Number(n) => out.push_str(&n.to_string()),
        }
    }
    out.push_str("}\n");
    out
}

/// A JSON string.
fn json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `at` as ISO 8601 in UTC, to the second: `2026-12-08T17:00:00Z`.
fn iso_utc(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`, for
/// days on or after the epoch).
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn times_are_iso_8601_utc_to_the_second() {
        assert_eq!(iso_utc(at(0)), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(at(951_782_400)), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(at(1_798_761_599)), "2026-12-31T23:59:59Z");
        assert_eq!(iso_utc(at(1_796_749_200)), "2026-12-08T17:00:00Z");
        assert_eq!(iso_utc(UNIX_EPOCH - Duration::from_secs(5)), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn a_line_is_the_contracts_json_with_its_newline() {
        let line = line(
            at(1_796_749_200),
            "save_committed",
            &[
                ("container", Field::Text("SARC0015")),
                ("version", Field::Number(226)),
                ("source", Field::Text("combo")),
                ("title", Field::Text("(Auto) \"Buck\"\\Me\u{1}")),
            ],
        );
        assert_eq!(
            line,
            "{\"t\":\"2026-12-08T17:00:00Z\",\"type\":\"save_committed\",\"container\":\"SARC0015\",\"version\":226,\
             \"source\":\"combo\",\"title\":\"(Auto) \\\"Buck\\\"\\\\Me\\u0001\"}\n"
        );
        let session = super::line(at(0), "session", &[("state", Field::Text("start"))]);
        assert_eq!(session, "{\"t\":\"1970-01-01T00:00:00Z\",\"type\":\"session\",\"state\":\"start\"}\n");
    }
}
