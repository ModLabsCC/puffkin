//! The server under test, running as its own process in a scratch folder.

use std::fmt::Write as _;
use std::io::Write as _;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use puffkin_profiler::report::Report;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::time::{Instant, sleep, timeout};

const START_TIMEOUT: Duration = Duration::from_mins(2);
const STOP_TIMEOUT: Duration = Duration::from_mins(1);
/// Naming the functions of a long recording takes a while.
const REPORT_TIMEOUT: Duration = Duration::from_mins(2);
const POLL: Duration = Duration::from_millis(100);
const READY_LINE: &str = "Server is now running";
const LOG_FILE: &str = "server.log";

pub struct Server {
    child: Child,
    stdin: ChildStdin,
    lines: Arc<Mutex<Vec<String>>>,
    folder: PathBuf,
    pub address: SocketAddr,
}

fn config(port: u16, view_distance: u8) -> String {
    format!(
        r#"seed = "42"
allow_flight = true
spawn_protection = 0
default_gamemode = "Creative"
[networking.java]
address = "127.0.0.1:{port}"
online_mode = false
encryption = false
view_distance = {view_distance}
[networking.java.authentication]
enabled = false
[networking.java.compression]
enabled = false
[networking.bedrock]
enabled = false
[networking.bedrock.nethernet]
enabled = false
[networking.voice_chat]
enabled = false
[commands]
use_tty = false
[logging]
color = false
[profiler]
auto_capture = false
"#
    )
}

impl Server {
    /// `extra_config` is added to the settings that every run uses.
    pub async fn start(
        binary: &Path,
        folder: &Path,
        view_distance: u8,
        extra_config: &str,
    ) -> Result<Self, String> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|error| format!("No free port: {error}"))?
            .port();
        let config = config(port, view_distance) + extra_config;
        std::fs::write(folder.join("puffkin.toml"), config)
            .map_err(|error| format!("Could not write the server config: {error}"))?;
        let mut child = Command::new(binary)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("Could not start {}: {error}", binary.display()))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("The server has no console".to_owned());
        };
        let lines = Arc::new(Mutex::new(Vec::new()));
        let log = std::fs::File::create(folder.join(LOG_FILE))
            .map_err(|error| format!("Could not create the server log: {error}"))?;
        let log = Arc::new(Mutex::new(log));
        tokio::spawn(collect_lines(stdout, lines.clone(), log.clone()));
        tokio::spawn(collect_lines(stderr, lines.clone(), log));

        let mut server = Self {
            child,
            stdin,
            lines,
            folder: folder.to_owned(),
            address: SocketAddr::from(([127, 0, 0, 1], port)),
        };
        server.wait_until_ready().await?;
        Ok(server)
    }

    async fn wait_until_ready(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline {
            if self.has_line(READY_LINE) {
                return Ok(());
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(format!(
                    "The server exited while starting ({status}):\n{}",
                    self.last_lines()
                ));
            }
            sleep(POLL).await;
        }
        Err(format!(
            "The server did not start in time:\n{}",
            self.last_lines()
        ))
    }

    fn has_line(&self, text: &str) -> bool {
        self.count_lines(text) > 0
    }

    pub fn count_lines(&self, text: &str) -> usize {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|line| line.contains(text))
            .count()
    }

    fn last_lines(&self) -> String {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines[lines.len().saturating_sub(10)..].join("\n")
    }

    /// Error lines the server logged.
    pub fn errors(&self) -> Vec<String> {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|line| line.contains("ERROR") || line.contains("panicked"))
            .cloned()
            .collect()
    }

    pub async fn command(&mut self, command: &str) -> Result<(), String> {
        let mut line = command.to_owned();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|error| format!("The server console is closed: {error}"))
    }

    /// Records a profile and returns it with the path of its JSON file.
    pub async fn profile(&mut self, seconds: u32, mode: &str) -> Result<(Report, PathBuf), String> {
        let mut command = format!("profiler start {seconds}");
        if !mode.is_empty() {
            let _ = write!(command, " {mode}");
        }
        self.command(&command).await?;
        let limit = Duration::from_secs(u64::from(seconds)) + REPORT_TIMEOUT;
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(path) = self.finished_report() {
                let text = std::fs::read_to_string(&path)
                    .map_err(|error| format!("Could not read the report: {error}"))?;
                let report = serde_json::from_str(&text)
                    .map_err(|error| format!("Could not parse the report: {error}"))?;
                return Ok((report, path));
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(format!(
                    "The server exited during the run ({status}):\n{}",
                    self.last_lines()
                ));
            }
            sleep(POLL).await;
        }
        Err(format!(
            "The server wrote no report. Does this build have /profiler?\n{}",
            self.last_lines()
        ))
    }

    fn finished_report(&self) -> Option<PathBuf> {
        std::fs::read_dir(self.folder.join("profiles"))
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
    }

    pub async fn stop(mut self) -> Result<(), String> {
        self.command("stop").await?;
        match timeout(STOP_TIMEOUT, self.child.wait()).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(status)) => Err(format!("The server stopped with {status}")),
            Ok(Err(error)) => Err(format!("Lost the server process: {error}")),
            Err(_) => Err("The server did not stop in time and was killed".to_owned()),
        }
    }
}

async fn collect_lines(
    output: impl tokio::io::AsyncRead + Unpin,
    lines: Arc<Mutex<Vec<String>>>,
    log: Arc<Mutex<std::fs::File>>,
) {
    let mut reader = BufReader::new(output).lines();
    while let Ok(Some(line)) = reader.next_line().await {
        let _ = writeln!(log.lock().unwrap_or_else(PoisonError::into_inner), "{line}");
        lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(line);
    }
}
