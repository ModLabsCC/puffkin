//! Reports crashes, rejected packets and lag to Sentry.
//!
//! The first report creates the client. That takes about 2 ms and a thread, which every start and
//! every healthy server would pay for otherwise.

mod server_state;

use std::{
    collections::BTreeSet,
    panic::PanicHookInfo,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use puffkin_config::SentryConfig;
use puffkin_core::{
    build_info::commit,
    server::{Server, ticker::Ticker},
};
use puffkin_profiler::{
    crash::{self, Crash},
    dump::ThreadDump,
    report::Report,
};
use sentry::{
    Client, ClientOptions, Level, Scope, TransportOptions,
    integrations::{
        backtrace::ProcessStacktraceIntegration, contexts::ContextIntegration,
        panic::PanicIntegration,
    },
    protocol::{Attachment, Context, Event, Exception, Frame, Map, Stacktrace, User},
    transports::ReqwestHttpTransportOptions,
    types::Dsn,
};
use tracing::{info, warn};

const DSN: &str = "https://5b4cf8eecaa2dfbb4dda18496159657a@mike.flwc.cc/34";
/// Jenkins sets this for builds of `main`. Others can have changes that nobody else knows.
const IS_OFFICIAL_BUILD: bool = option_env!("PUFFKIN_OFFICIAL_BUILD").is_some();
/// Limits how long an unreachable Sentry can hold up the reports behind it.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// The standard library runs everything that handles a panic inside of this function.
const PANIC_HANDLING: &str = "__rust_end_short_backtrace";

/// Limits how long a crash waits for the state of the server.
const STATE_TIMEOUT: Duration = Duration::from_secs(1);

/// Clients choose what they reject, so one of them must not be able to send any number of reports.
const MAX_REJECTED_PACKETS: usize = 10;
const MAX_REJECTION_LENGTH: usize = 200;

static REPORTER: OnceLock<Reporter> = OnceLock::new();
static SERVER: OnceLock<Weak<Server>> = OnceLock::new();

struct Reporter {
    config: SentryConfig,
    started: Instant,
    /// Never dropped, because dropping a client waits for its requests without a time limit.
    client: OnceLock<Option<Client>>,
}

/// Whether a build may send reports with these settings.
const fn may_report(config: &SentryConfig, is_official_build: bool) -> bool {
    config.enabled && (is_official_build || config.dsn.is_some())
}

pub fn enable(config: &SentryConfig) {
    if may_report(config, IS_OFFICIAL_BUILD) {
        let _ = REPORTER.set(Reporter {
            config: config.clone(),
            started: Instant::now(),
            client: OnceLock::new(),
        });
        if let Err(err) = crash::watch(report_crash) {
            warn!("Failed to watch for crashes: {err}");
        }
    }
}

/// Tells whoever runs the server that its crashes go to the developers of Puffkin.
pub fn announce() {
    if REPORTER.get().is_some_and(|it| it.config.dsn.is_none()) {
        info!(
            "Crashes are reported to the developers of Puffkin. `enabled` under [sentry] in puffkin.toml turns that off."
        );
    }
}

/// Adds the state of the server to reports, and starts to report the packets that clients reject
/// and, if that is turned on, lag.
pub fn watch(server: &Arc<Server>) {
    let _ = SERVER.set(Arc::downgrade(server));
    if REPORTER.get().is_some() {
        let _ = server.rejected_packet_listener.set(report_rejected_packet);
    }
    if REPORTER.get().is_some_and(|reporter| reporter.config.lag) {
        server.profiler.on_lag(report_lag);
    }
}

/// Queues a report without waiting for the network. Call it from the panic hook, after everything
/// the server itself has to do: a panic in here aborts the process.
pub fn report_panic(panic_info: &PanicHookInfo<'_>) {
    if let Some(reporter) = REPORTER.get() {
        let state = state_of_server(reporter.started);
        reporter.send(panic_event(panic_info), state, None);
    }
}

/// Reports a crash that is no panic, before the process ends. The crashed thread can hold any lock.
fn report_crash(crash: &Crash) {
    if let Some(reporter) = REPORTER.get() {
        let state = state_of_server(reporter.started);
        reporter.send(crash_event(crash), state, None);
        flush();
    }
}

/// Reports a tick that does not end. Every thread can hold any lock.
pub fn report_hanging_tick(threads: &[ThreadDump], description: String) {
    if let Some(reporter) = REPORTER.get() {
        let state = ask_server(reporter.started);
        let threads_file = Attachment {
            buffer: description.into_bytes(),
            filename: "threads.txt".into(),
            content_type: Some("text/plain".into()),
            ty: None,
        };
        reporter.send(hanging_tick_event(threads), state, Some(threads_file));
        flush();
    }
}

/// Reports each packet ID once. Runs on a thread that handles packets, so it must not wait.
fn report_rejected_packet(packet: i32, reason: &str) {
    static REPORTED: Mutex<BTreeSet<i32>> = Mutex::new(BTreeSet::new());
    let is_new = {
        let mut reported = REPORTED.lock().unwrap_or_else(PoisonError::into_inner);
        reported.len() < MAX_REJECTED_PACKETS && reported.insert(packet)
    };
    if !is_new {
        return;
    }
    let event = rejected_packet_event(packet, reason);
    let report = move || {
        if let Some(reporter) = REPORTER.get() {
            let server = SERVER.get().and_then(Weak::upgrade);
            let state = server.map(|it| server_state::now(&it, reporter.started.elapsed()));
            reporter.send(event, state.unwrap_or_default(), None);
        }
    };
    if let Err(err) = thread::Builder::new()
        .name("Rejected-Packet".into())
        .spawn(report)
    {
        warn!("Failed to report a rejected packet: {err}");
    }
}

fn report_lag(report: &Report) {
    if let Some(reporter) = REPORTER.get() {
        let state = server_state::during_lag(report, reporter.started.elapsed());
        let profile = Attachment {
            buffer: report.to_markdown().into_bytes(),
            filename: "profile.md".into(),
            content_type: Some("text/markdown".into()),
            ty: None,
        };
        reporter.send(lag_event(report), state, Some(profile));
    }
}

/// Waits a few seconds at most until the queued reports are sent. Call it before the process exits.
pub fn flush() {
    if let Some(Some(client)) = REPORTER.get().and_then(|it| it.client.get()) {
        client.flush(None);
    }
}

/// Only the first crash asks: the server stops after it, and asking can panic itself.
fn state_of_server(started: Instant) -> Map<String, Context> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if SERVER.get().is_none() || ASKED.swap(true, Ordering::Relaxed) {
        return Map::new();
    }
    ask_server(started)
}

fn ask_server(started: Instant) -> Map<String, Context> {
    let Some(server) = SERVER.get().and_then(Weak::upgrade) else {
        return Map::new();
    };
    within(STATE_TIMEOUT, move || {
        server_state::now(&server, started.elapsed())
    })
    .unwrap_or_default()
}

/// Works on another thread, because a panicking thread still holds its locks.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("Crash-State".into())
        .spawn(move || sender.send(work()))
        .ok()?;
    receiver.recv_timeout(limit).ok()
}

impl Reporter {
    fn send(
        &self,
        mut event: Event<'static>,
        state: Map<String, Context>,
        attachment: Option<Attachment>,
    ) {
        let client = self.client.get_or_init(|| create_client(&self.config));
        let Some(client) = client else { return };
        event.contexts.extend(state);
        event.user = self.config.user.clone().map(|id| User {
            id: Some(id),
            ..User::default()
        });
        event
            .tags
            .insert("commit".into(), commit().full_hash.into());
        for (name, value) in &self.config.tags {
            event.tags.insert(name.clone(), value.clone());
        }
        let mut scope = Scope::default();
        if let Some(attachment) = attachment {
            scope.add_attachment(attachment);
        }
        client.capture_event(event, Some(&scope));
    }
}

fn create_client(config: &SentryConfig) -> Option<Client> {
    let dsn = config.dsn.as_deref().unwrap_or(DSN);
    // The builder panics if it is not valid.
    if let Err(err) = dsn.parse::<Dsn>() {
        warn!("Failed to report to Sentry, the DSN in the settings is not valid: {err}");
        return None;
    }
    // One of the default integrations replaces the panic hook, which is not allowed inside of one.
    let mut options = ClientOptions::new();
    if let Some(environment) = &config.environment {
        options = options.environment(environment.clone());
    }
    let options = sentry::apply_defaults(
        options
            .dsn(dsn)
            .release(concat!("puffkin@", env!("PUFFKIN_VERSION")))
            .send_default_pii(true)
            // The compiler's part of a panic, which Sentry would take for the server's code.
            .in_app_exclude(["__rustc::"])
            .default_integrations(false)
            // The integration for contexts adds the name of the host.
            .before_send(|mut event| {
                event.server_name = None;
                Some(event)
            })
            .add_integration(ContextIntegration::new())
            .add_integration(ProcessStacktraceIntegration::new()),
    );
    // Sentry's own HTTP client panics if the system has no root certificates.
    let http = match puffkin_auth::client_builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
    {
        Ok(http) => http,
        Err(err) => {
            warn!("Failed to report to Sentry: {err:?}");
            return None;
        }
    };
    let transport =
        ReqwestHttpTransportOptions::from(TransportOptions::try_from_client_options(&options)?)
            .with_client(http)
            .build();
    Some(Client::from(options.transport(Arc::new(transport))))
}

fn panic_event(panic_info: &PanicHookInfo<'_>) -> Event<'static> {
    let mut event = PanicIntegration::new().event_from_panic_info(panic_info);
    // Sentry names an issue after the last function, which would be this one for every panic.
    for trace in event
        .exception
        .iter_mut()
        .filter_map(|it| it.stacktrace.as_mut())
    {
        let end = trace.frames.iter().rposition(|frame| {
            frame
                .function
                .as_ref()
                .is_some_and(|name| name.contains(PANIC_HANDLING))
        });
        trace.frames.truncate(end.unwrap_or(trace.frames.len()));
    }
    // Release builds have no line numbers in their stack traces.
    if let Some(location) = panic_info.location() {
        event.tags.insert("location".into(), location.to_string());
    }
    event
}

fn crash_event(crash: &Crash) -> Event<'static> {
    let frames = crash.functions.iter().rev().map(|function| Frame {
        function: Some(function.clone()),
        ..Frame::default()
    });
    Event {
        level: Level::Fatal,
        exception: vec![Exception {
            ty: crash.cause.into(),
            value: Some(format!("in the thread {}", crash.thread)),
            stacktrace: Some(Stacktrace {
                frames: frames.collect(),
                ..Stacktrace::default()
            }),
            ..Exception::default()
        }]
        .into(),
        ..Event::default()
    }
}

/// Shows the thread that does the work of the tick, or else the one that starts the ticks.
fn hanging_tick_event(threads: &[ThreadDump]) -> Event<'static> {
    let (thread, functions) = threads
        .iter()
        .find(|thread| thread.work.is_some())
        .or_else(|| threads.iter().find(|it| it.name == Ticker::THREAD_NAME))
        .map(|thread| (thread.name.clone(), thread.functions.clone()))
        .unwrap_or_default();
    Event {
        // The server can still go on.
        level: Level::Error,
        ..crash_event(&Crash {
            cause: "Hanging tick",
            thread,
            functions,
        })
    }
}

/// Each packet ID is one issue, whatever the client says about it.
fn rejected_packet_event(packet: i32, reason: &str) -> Event<'static> {
    let reason: String = reason.chars().take(MAX_REJECTION_LENGTH).collect();
    Event {
        level: Level::Error,
        message: Some(format!(
            "A Bedrock client rejected packet {packet}: {reason}"
        )),
        fingerprint: vec!["rejected packet".into(), packet.to_string().into()].into(),
        ..Event::default()
    }
}

/// Lag is one issue for each part of the tick that takes the most time.
fn lag_event(report: &Report) -> Event<'static> {
    let phase = report
        .phases
        .first()
        .map_or("unknown", |phase| phase.phase.as_str());
    Event {
        level: Level::Warning,
        message: Some(format!("Lag, most of it in: {phase}")),
        fingerprint: vec!["lag".into(), phase.to_owned().into()].into(),
        ..Event::default()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{SocketAddr, TcpListener},
        panic,
        sync::{Mutex, OnceLock, mpsc},
        thread,
        time::{Duration, Instant},
    };

    use puffkin_config::SentryConfig;
    use sentry::protocol::Map;

    use super::{
        MAX_REJECTION_LENGTH, Reporter, create_client, may_report, panic_event,
        rejected_packet_event, within,
    };

    /// Takes one report.
    fn sentry() -> (SocketAddr, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                request.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            request.read_exact(&mut body).unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
                .unwrap();
            sender.send(String::from_utf8(body).unwrap()).unwrap();
        });
        (address, receiver)
    }

    #[test]
    fn a_panic_is_sent_with_its_location_and_what_the_settings_add() {
        let (address, receiver) = sentry();
        let reporter = Reporter {
            config: SentryConfig {
                dsn: Some(format!("http://key@{address}/1")),
                environment: Some("a host".into()),
                user: Some("owner-7".into()),
                tags: [("server".into(), "server-3".into())].into(),
                ..SentryConfig::default()
            },
            started: Instant::now(),
            client: OnceLock::new(),
        };

        // The client is created inside the hook, where another panic would abort the process.
        panic::set_hook(Box::new(move |info| {
            reporter.send(panic_event(info), Map::new(), None);
            reporter.client.get().unwrap().as_ref().unwrap().flush(None);
        }));
        let line = line!() + 1;
        let panicked = thread::spawn(|| panic!("sent to Sentry")).join();
        let report = receiver.recv_timeout(Duration::from_secs(10));
        let _ = panic::take_hook();

        assert!(panicked.is_err());
        let report = report.unwrap();
        for expected in [
            r#""value":"sent to Sentry""#,
            &format!("error_reporting.rs:{line}:"),
            r#""environment":"a host""#,
            r#""user":{"id":"owner-7"}"#,
            r#""server":"server-3""#,
        ] {
            assert!(report.contains(expected), "{expected} is not in {report}");
        }
        for unwanted in ["panic_event", "server_name"] {
            assert!(!report.contains(unwanted), "{unwanted} is in {report}");
        }
    }

    /// The test runs itself again, because the crash ends the process.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn a_stack_overflow_is_sent_before_the_process_ends() {
        use std::{hint::black_box, os::unix::process::ExitStatusExt, process::Command};

        const NAME: &str =
            "error_reporting::tests::a_stack_overflow_is_sent_before_the_process_ends";
        const DSN: &str = "PUFFKIN_TEST_CRASH_DSN";
        #[expect(unconditional_recursion)]
        fn endless_recursion(depth: u64) -> u64 {
            black_box(endless_recursion(black_box(depth) + 1)) + depth
        }

        if let Ok(dsn) = std::env::var(DSN) {
            let limit = libc::rlimit {
                rlim_cur: 1,
                rlim_max: 1,
            };
            // SAFETY: Only sets a limit of this process: 1 turns off core dumps.
            unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const limit) };
            super::enable(&SentryConfig {
                dsn: Some(dsn),
                ..SentryConfig::default()
            });
            thread::Builder::new()
                .name("Recursive".into())
                .spawn(|| endless_recursion(0))
                .unwrap()
                .join()
                .unwrap();
            return;
        }

        let (address, receiver) = sentry();
        let crashed = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env(DSN, format!("http://key@{address}/1"))
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&crashed.stderr);
        assert_eq!(crashed.status.signal(), Some(libc::SIGABRT), "{output}");
        assert!(output.contains("has overflowed its stack"), "{output}");
        let report = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        for expected in [
            r#""type":"Stack overflow""#,
            r#""value":"in the thread Recursive""#,
            "endless_recursion",
            "thread_start",
        ] {
            assert!(report.contains(expected), "{expected} is not in {report}");
        }
    }

    /// The test runs itself again, because a process has one reporter and one working directory.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn a_hanging_tick_is_saved_and_sent() {
        use std::process::Command;

        use puffkin_profiler::scope::{self, Phase, WorldId};

        const NAME: &str = "error_reporting::tests::a_hanging_tick_is_saved_and_sent";
        const DSN: &str = "PUFFKIN_TEST_HANG_DSN";
        #[inline(never)]
        fn never_ends() {
            loop {
                std::hint::spin_loop();
            }
        }

        if let Ok(dsn) = std::env::var(DSN) {
            super::enable(&SentryConfig {
                dsn: Some(dsn),
                ..SentryConfig::default()
            });
            thread::Builder::new()
                .name("Simulation-0".into())
                .spawn(|| {
                    let _phase = scope::time(WorldId::NONE, Phase::Entities);
                    never_ends();
                })
                .unwrap();
            thread::sleep(Duration::from_millis(100));
            crate::watchdog::report(Duration::from_secs(16), Duration::from_millis(50));
            return;
        }

        let (address, receiver) = sentry();
        let folder = tempfile::tempdir().unwrap();
        let reported = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env(DSN, format!("http://key@{address}/1"))
            .current_dir(&folder)
            .output()
            .unwrap();
        assert!(reported.status.success(), "{reported:?}");

        let sent = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut saved = std::fs::read_dir(folder.path().join("crash-reports")).unwrap();
        let saved = std::fs::read_to_string(saved.next().unwrap().unwrap().path()).unwrap();
        for (expected, report) in [
            (r#""type":"Hanging tick""#, &sent),
            (r#""value":"in the thread Simulation-0""#, &sent),
            ("never_ends", &sent),
            ("Simulation-0 [server / entities]:", &sent),
            ("Simulation-0 [server / entities]:", &saved),
            ("takes 16.00 seconds so far (should be max 0.05)", &saved),
        ] {
            assert!(report.contains(expected), "{expected} is not in {report}");
        }
    }

    #[test]
    fn a_client_cannot_fill_a_report_about_a_rejected_packet() {
        let event = rejected_packet_event(76, &"ä".repeat(100_000));
        assert_eq!(
            event.message.unwrap().chars().count(),
            "A Bedrock client rejected packet 76: ".len() + MAX_REJECTION_LENGTH
        );
    }

    #[test]
    fn builds_of_others_only_report_to_a_project_of_their_own() {
        let ours = SentryConfig::default();
        let own = SentryConfig {
            dsn: Some("http://key@127.0.0.1/1".into()),
            ..SentryConfig::default()
        };
        let off = SentryConfig {
            enabled: false,
            ..own.clone()
        };
        assert!(may_report(&ours, true));
        assert!(!may_report(&ours, false));
        assert!(may_report(&own, false));
        assert!(!may_report(&off, true));
    }

    #[test]
    fn an_invalid_dsn_does_not_panic() {
        let config = SentryConfig {
            dsn: Some("not a DSN".into()),
            ..SentryConfig::default()
        };
        assert!(create_client(&config).is_none());
    }

    #[test]
    fn a_lock_of_the_panicking_thread_does_not_hold_up_the_report() {
        static LOCK: Mutex<u8> = Mutex::new(1);
        let limit = Duration::from_millis(50);
        let held = LOCK.lock().unwrap();
        assert_eq!(within(limit, || *LOCK.lock().unwrap()), None);
        drop(held);
        assert_eq!(
            within(Duration::from_secs(10), || *LOCK.lock().unwrap()),
            Some(1)
        );
    }
}
