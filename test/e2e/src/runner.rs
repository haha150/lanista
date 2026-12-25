//! Runs the suites, and prints what they do while they do it, like `go test -v`. The test runner of Rust has no subtests,
//! no skipping while a test runs, no cleanup and no time limit.

use std::any::Any;
use std::panic::{AssertUnwindSafe, Location, catch_unwind, resume_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub type Suite = (&'static str, fn(&T));

type Cleanup = Box<dyn FnOnce(&T) + Send>;

/// A running suite or subtest.
#[derive(Clone)]
pub struct T(Arc<Inner>);

struct Inner {
    name: String,
    parent: Option<T>,
    failed: AtomicBool,
    skipped: AtomicBool,
    cleanups: Mutex<Vec<Cleanup>>,
}

/// What `fatal` and `skip` unwind with. Any other panic is a mistake in a suite.
struct Stop;

impl T {
    fn new(name: String, parent: Option<T>) -> T {
        T(Arc::new(Inner {
            name,
            parent,
            failed: AtomicBool::new(false),
            skipped: AtomicBool::new(false),
            cleanups: Mutex::default(),
        }))
    }

    /// Runs a subtest. When it fails this test fails too, but goes on.
    pub fn run(&self, name: &str, test: impl FnOnce(&T)) {
        T::new(
            format!("{}/{}", self.0.name, name.replace(' ', "_")),
            Some(self.clone()),
        )
        .execute(test);
    }

    /// Runs a subtest for each name, all at the same time.
    pub fn run_at_once(&self, names: &[&str], test: impl Fn(&T, &str) + Sync) {
        thread::scope(|scope| {
            for name in names {
                scope.spawn(|| self.run(name, |t| test(t, name)));
            }
        });
    }

    /// Runs f at the end of this test, also after a failure. The last one that was added runs first.
    pub fn cleanup(&self, f: impl FnOnce(&T) + Send + 'static) {
        self.0.cleanups.lock().unwrap().push(Box::new(f));
    }

    #[track_caller]
    pub fn log(&self, message: impl AsRef<str>) {
        let place = Location::caller();
        let file = place.file().rsplit('/').next().unwrap_or_default();
        let message = message.as_ref().trim_end().replace('\n', "\n        ");
        println!("    {}: {file}:{}: {message}", self.0.name, place.line());
    }

    /// Reports a failure and goes on.
    #[track_caller]
    pub fn error(&self, message: impl AsRef<str>) {
        self.log(message);
        self.fail();
    }

    /// Reports a failure and ends the test.
    #[track_caller]
    pub fn fatal(&self, message: impl AsRef<str>) -> ! {
        self.error(message);
        self.stop()
    }

    #[track_caller]
    pub fn skip(&self, why: impl AsRef<str>) -> ! {
        self.log(why);
        self.0.skipped.store(true, SeqCst);
        self.stop()
    }

    /// Ends the test: what failed is reported already.
    pub fn stop(&self) -> ! {
        resume_unwind(Box::new(Stop))
    }

    pub fn failed(&self) -> bool {
        self.0.failed.load(SeqCst)
    }

    fn fail(&self) {
        self.0.failed.store(true, SeqCst);
        if let Some(parent) = &self.0.parent {
            parent.fail();
        }
    }

    fn execute(&self, test: impl FnOnce(&T)) {
        println!("=== RUN   {}", self.0.name);
        let start = Instant::now();
        self.catch(test);
        loop {
            let next = self.0.cleanups.lock().unwrap().pop(); // not locked while it runs: it may add another one
            let Some(cleanup) = next else { break };
            self.catch(cleanup);
        }
        println!(
            "--- {}: {} ({:.2}s)",
            self.result(),
            self.0.name,
            start.elapsed().as_secs_f64()
        );
    }

    fn catch(&self, f: impl FnOnce(&T)) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| f(self)))
            && !panic.is::<Stop>()
        {
            self.error(format!("panic: {}", panic_text(panic.as_ref())));
        }
    }

    fn result(&self) -> &'static str {
        if self.failed() {
            "FAIL"
        } else if self.0.skipped.load(SeqCst) {
            "SKIP"
        } else {
            "PASS"
        }
    }

    /// A directory that is removed at the end of the test.
    pub fn temp_dir(&self) -> PathBuf {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().to_path_buf();
        self.cleanup(move |_| drop(dir));
        path
    }
}

fn panic_text(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or(panic.downcast_ref::<&str>().copied())
        .unwrap_or("no message")
}

/// The command line: [NAME...] [--parallel N] [--timeout 90s|60m|8h] [--list]
#[derive(Debug, PartialEq)]
struct Options {
    /// How the names of the suites begin; empty = all
    names: Vec<String>,
    parallel: usize,
    timeout: Option<Duration>,
    list: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
        let cpus = thread::available_parallelism().map_or(1, usize::from);
        let mut options = Options {
            names: Vec::new(),
            parallel: cpus,
            timeout: None,
            list: false,
        };
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--parallel" => {
                    let text = value()?;
                    options.parallel = text
                        .parse()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or(format!("--parallel {text}: not a number above 0"))?;
                }
                "--timeout" => {
                    let text = value()?;
                    options.timeout = Some(
                        parse_duration(&text)
                            .ok_or(format!("--timeout {text}: write 90s, 60m or 8h"))?,
                    );
                }
                "--list" => options.list = true,
                name if !name.starts_with('-') => options.names.push(name.into()),
                _ => return Err(format!("unknown option {arg}")),
            }
        }
        Ok(options)
    }

    fn selects(&self, name: &str) -> bool {
        self.names.is_empty() || self.names.iter().any(|start| name.starts_with(start))
    }
}

fn parse_duration(text: &str) -> Option<Duration> {
    let (number, unit) = text.split_at_checked(text.len().checked_sub(1)?)?;
    let number: u32 = number.parse().ok()?;
    let unit = match unit {
        "s" => Duration::from_secs(1),
        "m" => Duration::from_mins(1),
        "h" => Duration::from_hours(1),
        _ => return None,
    };
    Some(unit * number)
}

/// The main function of a test program.
pub fn main(suites: &[Suite]) -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let selected: Vec<Suite> = suites
        .iter()
        .copied()
        .filter(|(name, _)| options.selects(name))
        .collect();
    if options.list {
        selected.iter().for_each(|(name, _)| println!("{name}"));
        return ExitCode::SUCCESS;
    }
    if selected.is_empty() {
        eprintln!(
            "no suite has a name that starts with {}",
            options.names.join(" or ")
        );
        return ExitCode::from(2);
    }
    let results = run_suites(&selected, options.parallel, options.timeout);
    let names = |wanted: &str| {
        results
            .iter()
            .filter(|(_, result)| *result == wanted)
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
    };
    let (passed, failed, skipped) = (names("PASS"), names("FAIL"), names("SKIP"));
    println!(
        "{} passed, {} failed, {} skipped",
        passed.len(),
        failed.len(),
        skipped.len()
    );
    if failed.is_empty() {
        println!("PASS");
        return ExitCode::SUCCESS;
    }
    println!("FAIL: {}", failed.join(", "));
    ExitCode::FAILURE
}

/// Runs the suites, `parallel` at once, and returns the name and result of each.
fn run_suites(
    suites: &[Suite],
    parallel: usize,
    timeout: Option<Duration>,
) -> Vec<(&'static str, &'static str)> {
    let waiting = Mutex::new(suites.iter());
    let running = Arc::new(Mutex::new(Vec::new()));
    let results = Mutex::new(Vec::new());
    if let Some(timeout) = timeout {
        let running = running.clone();
        thread::spawn(move || {
            thread::sleep(timeout);
            // Without cleanup, which could take just as long. The next run removes what is left.
            println!(
                "FAIL: time is over after {}s, still running: {}",
                timeout.as_secs(),
                running.lock().unwrap().join(", ")
            );
            std::process::exit(2);
        });
    }
    thread::scope(|scope| {
        for _ in 0..parallel.min(suites.len()) {
            scope.spawn(|| {
                loop {
                    let next = waiting.lock().unwrap().next();
                    let Some((name, suite)) = next else { break };
                    running.lock().unwrap().push(*name);
                    let t = T::new(name.to_string(), None);
                    t.execute(suite);
                    running.lock().unwrap().retain(|other| other != name);
                    results.lock().unwrap().push((*name, t.result()));
                }
            });
        }
    });
    results.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Runs a test and returns its result and the lines that it added to the list.
    fn result_of(
        test: impl FnOnce(&T, &Arc<Mutex<Vec<&'static str>>>),
    ) -> (&'static str, Vec<&'static str>) {
        let lines = Arc::default();
        let t = T::new("Test".into(), None);
        t.execute(|t| test(t, &lines));
        (t.result(), lines.lock().unwrap().clone())
    }

    #[test]
    fn cleanup_runs_after_every_end() {
        let ends: [Suite; 5] = [
            ("PASS", |_| ()),
            ("FAIL", |t| t.error("goes on")),
            ("FAIL", |t| t.fatal("stops")),
            ("FAIL", |_| panic!("a mistake in a suite")),
            ("SKIP", |t| t.skip("nothing to do")),
        ];
        for (want, end) in ends {
            let got = result_of(|t, lines| {
                let (first, second) = (lines.clone(), lines.clone());
                t.cleanup(move |_| first.lock().unwrap().push("first"));
                t.cleanup(move |t| {
                    second.lock().unwrap().push("second");
                    if t.failed() {
                        t.fatal("a cleanup that fails does not stop the others");
                    }
                });
                end(t);
            });
            assert_eq!(got, (want, vec!["second", "first"]));
        }
    }

    #[test]
    fn a_failed_subtest_fails_its_parents_and_they_go_on() {
        let got = result_of(|t, lines| {
            t.run("outer", |t| {
                t.run("inner", |t| {
                    let lines = lines.clone();
                    t.cleanup(move |_| lines.lock().unwrap().push("cleanup of inner"));
                    t.fatal("no");
                });
                lines.lock().unwrap().push("outer goes on");
            });
            t.run("next", |t| assert!(!t.failed()));
            lines.lock().unwrap().push("the end");
        });
        assert_eq!(
            got,
            ("FAIL", vec!["cleanup of inner", "outer goes on", "the end"])
        );
        assert_eq!(
            result_of(|t, _| t.run("skipped", |t| t.skip("no key"))).0,
            "PASS"
        );
    }

    #[test]
    fn subtests_at_once() {
        let barrier = std::sync::Barrier::new(3); // passes only when all three are there
        let t = T::new("Test".into(), None);
        t.execute(|t| {
            t.run_at_once(&["a", "b", "c"], |t, name| {
                barrier.wait();
                if name == "b" {
                    t.fatal("b fails");
                }
            });
        });
        assert_eq!(t.result(), "FAIL");
    }

    #[test]
    fn temp_dir_is_removed() {
        let mut dir = PathBuf::new();
        T::new("Test".into(), None).execute(|t| {
            dir = t.temp_dir();
            assert!(dir.is_dir());
            t.fatal("the end");
        });
        assert!(dir.is_absolute() && !dir.exists());
    }

    #[test]
    fn suites_run_in_parallel_up_to_the_limit() {
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static MOST: AtomicUsize = AtomicUsize::new(0);
        fn busy(_: &T) {
            MOST.fetch_max(NOW.fetch_add(1, SeqCst) + 1, SeqCst);
            thread::sleep(Duration::from_millis(50));
            NOW.fetch_sub(1, SeqCst);
        }
        let suites: Vec<Suite> = ["a", "b", "c", "d", "e", "f"]
            .map(|name| (name, busy as fn(&T)))
            .to_vec();
        assert_eq!(run_suites(&suites, 2, None).len(), 6);
        assert_eq!(MOST.load(SeqCst), 2);
        MOST.store(0, SeqCst);
        run_suites(&suites, 1, None);
        assert_eq!(MOST.load(SeqCst), 1);
    }

    #[test]
    fn options() {
        let parse = |line: &str| Options::parse(line.split_whitespace().map(String::from));
        let got = parse("TestE2E --parallel 3 --timeout 8h").unwrap();
        assert_eq!(
            got,
            Options {
                names: vec!["TestE2E".into()],
                parallel: 3,
                timeout: Some(Duration::from_hours(8)),
                list: false
            }
        );
        assert!(got.selects("TestE2EVMs") && !got.selects("TestAPISmoke"));
        assert!(parse("").unwrap().selects("TestAPISmoke"));
        for wrong in [
            "--parallel 0",
            "--parallel",
            "--timeout 8",
            "--timeout h",
            "--timeout 5é",
            "--run x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
