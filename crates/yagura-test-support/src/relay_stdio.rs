//! The window's relay (`yagura-mcp`) running as a child whose stdin and stdout
//! the test speaks as the CLI does: one JSON-RPC message per line.
//!
//! The workspace does not enable `rmcp`'s client features, so the lines are
//! written and read by hand.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{ExitStatus, Stdio};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;

use yagura_protocol::relay::RELAY_ERROR_CODE;

use crate::HANG_GUARD;

/// The word and the text of an error a relay or a daemon wrote itself to a
/// `tools/call`: a result with `isError: true` and one text content that
/// leads with the word.
///
/// # Panics
///
/// Panics when `answer` is not that shape, naming it.
#[must_use]
pub fn tool_call_error(answer: &Value) -> (String, String) {
    let result = answer
        .get("result")
        .unwrap_or_else(|| panic!("a tools/call error is a result with isError, got {answer}"));
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "a tools/call error carries isError: true, got {answer}"
    );
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("a tools/call error carries one text content, got {answer}"))
        .to_string();
    let word = leading_word(&text);
    (word, text)
}

/// The word of an error a relay wrote itself to a request other than
/// `tools/call`: a JSON-RPC error of the relay's code whose `data.code` is the
/// word and whose message leads with it.
///
/// # Panics
///
/// Panics when `answer` is not that shape, naming it.
#[must_use]
pub fn rpc_error_word(answer: &Value) -> String {
    let error = answer
        .get("error")
        .unwrap_or_else(|| panic!("expected a JSON-RPC error, got {answer}"));
    assert_eq!(
        error.get("code").and_then(Value::as_i64),
        Some(RELAY_ERROR_CODE),
        "the relay's own error carries its code, got {answer}"
    );
    let word = error["data"]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("the relay's own error names its word in data.code: {answer}"))
        .to_string();
    let message = error["message"].as_str().unwrap_or_default();
    assert_eq!(
        leading_word(message),
        word,
        "the message leads with the same word, got {answer}"
    );
    word
}

fn leading_word(text: &str) -> String {
    text.split(':').next().unwrap_or_default().to_string()
}

/// Variables removed from every relay's environment before the test's own
/// are applied, so no ambient value of the test runner's shell (such as a
/// developer's `YAGURA_INSTANCE=dev`) changes which daemon it dials or which
/// window it names.
const CLEARED_ENV: [&str; 6] = [
    "YAGURA_INSTANCE",
    "YAGURA_STORE_DB",
    "YAGURA_WINDOW_ID",
    "YAGURA_STATUS_TOKEN",
    "YAGURA_WINDOW_SERVER",
    "YAGURA_MCP_BRIDGE",
];

/// A relay process with its stdin and stdout piped to the test. Killed on
/// drop, so a failing assertion never leaves it running.
pub struct RelayProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    // Reads stderr to its end from the start, so a relay writing to it never
    // blocks on a full pipe.
    stderr: Option<JoinHandle<Vec<u8>>>,
}

impl RelayProcess {
    /// Starts the relay executable `bin` with [`CLEARED_ENV`] removed, then
    /// `env` set and `args` on its command line. The test's own environment
    /// is not changed.
    ///
    /// # Panics
    ///
    /// Panics if the process cannot be started.
    // The relay is started the way a CLI starts its MCP server: as a plain
    // child process with piped stdio, which no window spawn of yagura-os is.
    #[allow(clippy::disallowed_methods)]
    #[must_use]
    pub fn spawn(bin: &Path, env: &[(&str, &str)], args: &[&OsStr]) -> Self {
        let mut command = Command::new(bin);
        command.args(args);
        for name in CLEARED_ENV {
            command.env_remove(name);
        }
        command
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .unwrap_or_else(|err| panic!("failed to start the relay {}: {err}", bin.display()));
        let stdin = child.stdin.take().expect("the relay's stdin is piped");
        let stdout = child.stdout.take().expect("the relay's stdout is piped");
        let mut stderr = child.stderr.take().expect("the relay's stderr is piped");
        let stderr = tokio::spawn(async move {
            let mut collected = Vec::new();
            // A read error ends the collection with what was read so far.
            let _ = stderr.read_to_end(&mut collected).await;
            collected
        });
        Self {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
            stderr: Some(stderr),
        }
    }

    /// The relay's process id while it runs.
    #[must_use]
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    /// Writes `message` as one line of compact JSON.
    pub async fn send(&mut self, message: &Value) {
        self.send_raw(&message.to_string()).await;
    }

    /// Writes `line` and a newline, whatever `line` holds.
    ///
    /// # Panics
    ///
    /// Panics if the relay's stdin was closed or cannot be written.
    pub async fn send_raw(&mut self, line: &str) {
        let stdin = self
            .stdin
            .as_mut()
            .expect("the relay's stdin is still open");
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        stdin
            .write_all(&bytes)
            .await
            .expect("write a line to the relay's stdin");
        stdin.flush().await.expect("flush the relay's stdin");
    }

    /// The next line the relay writes, or `None` once its stdout ended.
    ///
    /// # Panics
    ///
    /// Panics if no line comes within [`HANG_GUARD`], or on a line that is
    /// not JSON.
    pub async fn next_line_or_closed(&mut self) -> Option<Value> {
        let mut line = String::new();
        let read = tokio::time::timeout(HANG_GUARD, self.stdout.read_line(&mut line))
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for a line on the relay's stdout"));
        match read {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap_or_else(|err| {
                panic!("the relay must write JSON-RPC lines ({err}); it wrote {line:?}")
            })),
        }
    }

    /// The next line the relay writes.
    ///
    /// # Panics
    ///
    /// Panics as [`Self::next_line_or_closed`] does, and if stdout ended.
    pub async fn next_line(&mut self) -> Value {
        self.next_line_or_closed()
            .await
            .expect("the relay's stdout ended")
    }

    /// Reads lines until the answer to the request `id` (a line carrying that
    /// `id` and no `method`), and returns it with every line read before it.
    pub async fn answer_with_preceding(&mut self, id: &Value) -> (Value, Vec<Value>) {
        let mut before = Vec::new();
        loop {
            let line = self.next_line().await;
            if line.get("method").is_none() && line.get("id") == Some(id) {
                return (line, before);
            }
            before.push(line);
        }
    }

    /// The answer to the request `id`; see [`Self::answer_with_preceding`].
    pub async fn answer(&mut self, id: &Value) -> Value {
        self.answer_with_preceding(id).await.0
    }

    /// Closes the relay's stdin, as a CLI ending its MCP server does.
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Kills the relay and waits for it to be gone.
    pub async fn kill(&mut self) {
        let _ = self.child.kill().await;
    }

    /// Waits for the relay to end by itself and returns how it ended.
    ///
    /// # Panics
    ///
    /// Panics if it has not ended within [`HANG_GUARD`].
    pub async fn exited(&mut self) -> ExitStatus {
        tokio::time::timeout(HANG_GUARD, self.child.wait())
            .await
            .unwrap_or_else(|_| panic!("the relay did not end within {HANG_GUARD:?}"))
            .expect("wait for the relay")
    }

    /// Everything the relay wrote to stderr, read lossily as UTF-8. Call it
    /// after [`Self::exited`]: it waits for stderr to end, which a running
    /// relay does not do.
    ///
    /// # Panics
    ///
    /// Panics if stderr has not ended within [`HANG_GUARD`], if the reading
    /// task failed, or on a second call.
    pub async fn stderr_text(&mut self) -> String {
        let task = self
            .stderr
            .take()
            .expect("the relay's stderr is taken once");
        let bytes = tokio::time::timeout(HANG_GUARD, task)
            .await
            .unwrap_or_else(|_| panic!("the relay's stderr did not end within {HANG_GUARD:?}"))
            .expect("read the relay's stderr");
        String::from_utf8_lossy(&bytes).into_owned()
    }
}
