use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);

pub fn uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap();
    let path = path.to_str().unwrap();
    format!(
        "file://{}",
        path.replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
    )
}

pub struct Client {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
}

impl Client {
    pub fn launch(cwd: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("lsp")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let input = child.stdin.take().unwrap();
        let (tx, messages) = mpsc::channel();
        let reader = thread::spawn(move || {
            loop {
                let mut header = String::new();
                if output.read_line(&mut header).unwrap() == 0 {
                    break;
                }
                let length: usize = header
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .trim_end()
                    .parse()
                    .unwrap();
                header.clear();
                output.read_line(&mut header).unwrap();
                assert_eq!(header, "\r\n");
                let mut bytes = vec![0; length];
                std::io::Read::read_exact(&mut output, &mut bytes).unwrap();
                if tx.send(serde_json::from_slice(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            input,
            messages,
            reader: Some(reader),
            next_id: 0,
        };
        let capabilities = client.request("initialize", json!({"capabilities": {}}));
        assert_eq!(capabilities["capabilities"]["positionEncoding"], "utf-16");
        assert_eq!(
            capabilities["capabilities"]["textDocumentSync"]["change"],
            2
        );
        client.notify("initialized", json!({}));
        client
    }

    fn send(&mut self, mut msg: Value) {
        msg["jsonrpc"] = json!("2.0");
        let text = msg.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        self.input.flush().unwrap();
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"method": method, "params": params}));
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.request_observing(method, params, |_| {})
    }

    pub fn request_observing(
        &mut self,
        method: &str,
        params: Value,
        mut notify: impl FnMut(&Value),
    ) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"method": method, "params": params, "id": id}));
        let response = self.receive(|msg| {
            if msg.get("method").is_some() {
                notify(msg);
            }
            msg["id"] == id
        });
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    fn receive(&self, mut matches: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "LSP response timed out");
            let message = self.messages.recv_timeout(remaining).expect("LSP response");
            assert_eq!(message["jsonrpc"], "2.0");
            if matches(&message) {
                return message;
            }
        }
    }

    pub fn diagnostics(&self, uri: &str) -> Value {
        self.receive(|msg| {
            msg["method"] == "textDocument/publishDiagnostics" && msg["params"]["uri"] == uri
        })["params"]
            .clone()
    }

    pub fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "vero", "version": 1, "text": text}}),
        );
    }

    pub fn change(&mut self, uri: &str, version: u64, text: &str) {
        self.notify("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}));
    }

    /// Incremental `didChange`: each entry is
    /// `(start_line, start_character, end_line, end_character, text)` with
    /// UTF-16 positions, applied sequentially by the server.
    #[allow(dead_code)] // Used by incremental_lsp; other suites share this client.
    pub fn change_ranges(
        &mut self,
        uri: &str,
        version: u64,
        changes: &[(usize, usize, usize, usize, &str)],
    ) {
        let content: Vec<Value> = changes
            .iter()
            .map(|(sl, sc, el, ec, text)| {
                json!({"range": {"start": {"line": sl, "character": sc}, "end": {"line": el, "character": ec}}, "text": text})
            })
            .collect();
        self.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": content}),
        );
    }

    pub fn close(&mut self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }

    pub fn finish(mut self) {
        assert_eq!(self.request("shutdown", Value::Null), Value::Null);
        self.notify("exit", Value::Null);
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "LSP exit timed out");
            thread::sleep(Duration::from_millis(5));
        };
        assert!(self.reader.take().unwrap().join().is_ok());
        assert!(status.success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

pub fn range(line: usize, start: usize, end: usize) -> Value {
    json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}})
}

pub fn at(uri: &str, line: usize, character: usize) -> Value {
    json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
}
