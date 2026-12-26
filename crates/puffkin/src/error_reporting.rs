//! Reports panics to Sentry.
//!
//! The first panic creates the client. That takes about 2 ms and a thread, which every start and
//! every healthy server would pay for otherwise.

use std::{
    panic::PanicHookInfo,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use puffkin_core::build_info::commit;
use sentry::{
    Client, ClientOptions, TransportOptions,
    integrations::{
        backtrace::ProcessStacktraceIntegration, contexts::ContextIntegration,
        panic::PanicIntegration,
    },
    transports::ReqwestHttpTransportOptions,
};
use tracing::warn;

const DSN: &str = "https://5b4cf8eecaa2dfbb4dda18496159657a@mike.flwc.cc/34";
/// Limits how long an unreachable Sentry can hold up the reports behind it.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// The standard library runs everything that handles a panic inside of this function.
const PANIC_HANDLING: &str = "__rust_end_short_backtrace";

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Never dropped, because dropping a client waits for its requests without a time limit.
static CLIENT: OnceLock<Option<Client>> = OnceLock::new();

pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Queues a report without waiting for the network. Call it from the panic hook, after everything
/// the server itself has to do: a panic in here aborts the process.
pub fn report_panic(panic_info: &PanicHookInfo<'_>) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Some(client) = CLIENT.get_or_init(|| create_client(DSN)) {
        send_panic(client, panic_info);
    }
}

/// Waits a few seconds at most until the queued reports are sent. Call it before the process exits.
pub fn flush() {
    if let Some(Some(client)) = CLIENT.get() {
        client.flush(None);
    }
}

fn create_client(dsn: &str) -> Option<Client> {
    // One of the default integrations replaces the panic hook, which is not allowed inside of one.
    let options = sentry::apply_defaults(
        ClientOptions::new()
            .dsn(dsn)
            .maybe_release(sentry::release_name!())
            .send_default_pii(true)
            // The compiler's part of a panic, which Sentry would take for the server's code.
            .in_app_exclude(["__rustc::"])
            .default_integrations(false)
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
            warn!("Failed to report the crash: {err:?}");
            return None;
        }
    };
    let transport =
        ReqwestHttpTransportOptions::from(TransportOptions::try_from_client_options(&options)?)
            .with_client(http)
            .build();
    Some(Client::from(options.transport(Arc::new(transport))))
}

fn send_panic(client: &Client, panic_info: &PanicHookInfo<'_>) {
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
        .tags
        .insert("commit".into(), commit().full_hash.into());
    client.capture_event(event, None);
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        panic,
        sync::mpsc,
        thread,
        time::Duration,
    };

    use super::{create_client, send_panic};

    #[test]
    fn a_panic_is_sent_with_its_location() {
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

        // The client is created inside the hook, where another panic would abort the process.
        panic::set_hook(Box::new(move |info| {
            let client = create_client(&format!("http://key@{address}/1")).unwrap();
            send_panic(&client, info);
            client.flush(None);
        }));
        let line = line!() + 1;
        let panicked = thread::spawn(|| panic!("sent to Sentry")).join();
        let report = receiver.recv_timeout(Duration::from_secs(10));
        let _ = panic::take_hook();

        assert!(panicked.is_err());
        let report = report.unwrap();
        assert!(report.contains(r#""value":"sent to Sentry""#), "{report}");
        assert!(
            report.contains(&format!("error_reporting.rs:{line}:")),
            "{report}"
        );
        assert!(!report.contains("send_panic"), "{report}");
    }
}
