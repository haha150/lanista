//! Output. Text for the person at the terminal goes through [`log!`] and [`say!`], which never fail: a lost terminal must
//! not stop an update. The API reports with `tracing`, shown in the same style as the Go version.

use std::fmt;
use std::io::{self, IsTerminal};

use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

/// Writes a line to standard error.
macro_rules! log {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

/// Writes a line to standard output.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

pub(crate) use {log, say};

pub fn init(debug: bool) {
    // The libraries would drown our own messages
    let level = if debug { "debug" } else { "info" };
    let filter = format!("warn,lanista_server={level},lanista_api={level},lanista_core={level}");
    let color = io::stderr().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var_os("TERM").is_none_or(|term| term != "dumb");
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_ansi(color)
        .event_format(Pretty)
        .try_init();
}

/// `[INFO] message {fields as JSON}`
struct Pretty;

impl<S, N> FormatEvent<S, N> for Pretty
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _: &FmtContext<'_, S, N>,
        mut out: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let (name, color) = match *event.metadata().level() {
            Level::ERROR => ("ERROR", 31),
            Level::WARN => ("WARN", 33),
            Level::INFO => ("INFO", 34),
            Level::DEBUG | Level::TRACE => ("DEBUG", 35),
        };
        let ansi = out.has_ansi_escapes();
        let paint = |color: u8, text: &str| match ansi {
            true => format!("\x1b[{color}m{text}\x1b[0m"),
            false => text.to_owned(),
        };
        write!(
            out,
            "{} {}",
            paint(color, &format!("[{name}]")),
            paint(36, &fields.message)
        )?;
        if !fields.other.is_empty() {
            let json = serde_json::to_string_pretty(&fields.other).map_err(|_| fmt::Error)?;
            write!(out, " {}", paint(37, &json))?;
        }
        writeln!(out)
    }
}

#[derive(Default)]
struct Fields {
    message: String,
    other: Map<String, Value>,
}

impl Fields {
    fn add(&mut self, field: &Field, value: Value) {
        self.other.insert(field.name().to_owned(), value);
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        match field.name() {
            "message" => self.message = format!("{value:?}"),
            _ => self.add(field, format!("{value:?}").into()),
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "message" => value.clone_into(&mut self.message),
            _ => self.add(field, value.into()),
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.add(field, value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.add(field, value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.add(field, value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.add(field, value.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn format() {
        for (ansi, want) in [
            (
                false,
                "[INFO] started\n[WARN] careful {\n  \"name\": \"x\",\n  \"port\": 8080\n}\n",
            ),
            (
                true,
                "\x1b[34m[INFO]\x1b[0m \x1b[36mstarted\x1b[0m\n\
                 \x1b[33m[WARN]\x1b[0m \x1b[36mcareful\x1b[0m \x1b[37m{\n  \"name\": \"x\",\n  \"port\": 8080\n}\x1b[0m\n",
            ),
        ] {
            let buffer = Buffer::default();
            let writer = buffer.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_writer(move || writer.clone())
                .with_ansi(ansi)
                .event_format(Pretty)
                .finish();
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!("started");
                tracing::warn!(port = 8080, name = "x", "careful");
            });
            assert_eq!(
                String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap(),
                want
            );
        }
    }
}
