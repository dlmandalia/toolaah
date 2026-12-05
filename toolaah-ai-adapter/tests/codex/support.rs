//! A fake `codex` executable for the CR-057 step: a POSIX `sh` script that
//! speaks the app-server JSON-RPC lines the step sends, records each start
//! and each `turn/start` line, and plays one scripted turn. It never calls
//! the network and holds no credential.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

/// The account `account/read` returns when signed in.
const SIGNED_IN: &str = r#"{"type":"chatgpt","email":null,"planType":"plus"}"#;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// What the fake does after it answers `turn/start`: shell lines.
#[derive(Clone)]
pub struct Turn(String);

impl Turn {
    /// Prints each JSON line as given.
    pub fn lines(lines: &[Value]) -> Turn {
        Turn(emit(lines.iter().map(Value::to_string)))
    }

    /// An agent message with `text`, then a completed turn.
    pub fn reply(text: &str) -> Turn {
        Turn::lines(&[
            agent_message(text),
            turn_completed("completed", Value::Null),
        ])
    }

    /// A failed turn carrying `error`.
    pub fn failed(error: Value) -> Turn {
        Turn::lines(&[turn_completed("failed", error)])
    }

    /// Raw shell, for output that is not one JSON line.
    pub fn shell(sh: &str) -> Turn {
        Turn(sh.to_owned())
    }

    /// Starts a background `sleep` (the grandchild), records its PID, waits.
    pub fn hang() -> Turn {
        Turn(format!("{SLEEP}; wait"))
    }

    /// Starts the grandchild, prints each JSON line, then waits.
    pub fn lines_then_hang(lines: &[Value]) -> Turn {
        Turn(format!("{SLEEP}; {}; wait", Turn::lines(lines).0))
    }
}

const SLEEP: &str = r#"sleep 300 </dev/null >/dev/null 2>&1 & echo $! > "$d/grandchild""#;

/// An `item/started` or `item/completed` line for an item of type `kind`.
pub fn item(method: &str, kind: &str, thread: &str) -> Value {
    json!({
        "method": method,
        "params": {
            "threadId": thread,
            "turnId": "u1",
            "item": { "type": kind, "id": "i1" }
        }
    })
}

/// `printf` lines for `items`; JSON here never holds a single quote.
fn emit(items: impl Iterator<Item = String>) -> String {
    let quoted: Vec<String> = items.map(|l| format!("'{l}'")).collect();
    format!("printf '%s\\n' {}", quoted.join(" "))
}

pub fn agent_message(text: &str) -> Value {
    json!({
        "method": "item/completed",
        "params": {
            "threadId": "t1",
            "turnId": "u1",
            "completedAtMs": 0,
            "item": { "type": "agentMessage", "id": "m1", "text": text }
        }
    })
}

pub fn turn_completed(status: &str, error: Value) -> Value {
    json!({
        "method": "turn/completed",
        "params": {
            "threadId": "t1",
            "turn": { "id": "u1", "items": [], "status": status, "error": error }
        }
    })
}

pub fn error_notification(error: Value) -> Value {
    json!({
        "method": "error",
        "params": { "threadId": "t1", "turnId": "u1", "willRetry": true, "error": error }
    })
}

/// How the fake behaves.
pub struct Fake {
    /// Seconds slept before the first line is read (a cold start).
    pub cold_secs: f32,
    /// Whether `account/read` returns an account.
    pub signed_in: bool,
    /// What each turn does.
    pub turn: Turn,
}

impl Fake {
    pub fn turn(turn: Turn) -> Fake {
        Fake {
            cold_secs: 0.0,
            signed_in: true,
            turn,
        }
    }
}

/// A written fake and its scratch directory.
pub struct FakeCli {
    pub dir: PathBuf,
    pub program: PathBuf,
}

impl FakeCli {
    pub fn new(name: &str, fake: Fake) -> FakeCli {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("toolaah-cr057-{}-{name}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        let program = dir.join("codex");
        let account = if fake.signed_in { SIGNED_IN } else { "null" };
        let script = format!(
            r#"#!/bin/sh
d='{dir}'
[ "$1" = "--probe" ] && exit 0
echo $$ >> "$d/starts"
[ "$*" = "app-server --listen stdio://" ] || exit 64
sleep {cold}
while IFS= read -r line; do
  # Builtins only: a warm turn forks nothing, even on a loaded host.
  id=${{line#\{{\"id\":}}
  id=${{id%%,*}}
  case "$line" in
    *'"method":"turn/start"'*)
      printf '%s\n' "$line" >> "$d/turns"
      printf '{{"id":%s,"result":{{"turn":{{"id":"u1","items":[],"status":"inProgress"}}}}}}\n' "$id"
      {turn}
      ;;
    *'"method":"thread/start"'*)
      printf '%s\n' "$line" >> "$d/threads"
      printf '{{"id":%s,"result":{{"thread":{{"id":"t1"}}}}}}\n' "$id"
      ;;
    *'"method":"account/read"'*)
      printf '{{"id":%s,"result":{{"account":{account},"requiresOpenaiAuth":true}}}}\n' "$id"
      ;;
    *'"method":"initialize"'*)
      printf '{{"id":%s,"result":{{"userAgent":"fake"}}}}\n' "$id"
      ;;
  esac
done
"#,
            dir = dir.display(),
            cold = fake.cold_secs,
            turn = fake.turn.0,
        );
        fs::write(&program, script).expect("write fake");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("chmod fake");
        // Another test thread may fork while the file is open for writing;
        // exec then fails with "text file busy" until that child execs.
        for _ in 0..100 {
            match Command::new(&program).arg("--probe").status() {
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("probe fake: {e}"),
            }
        }
        FakeCli { dir, program }
    }

    /// PIDs of every start, in order.
    pub fn starts(&self) -> Vec<u32> {
        read_lines(&self.dir.join("starts"))
            .iter()
            .filter_map(|l| l.parse().ok())
            .collect()
    }

    /// Every `turn/start` line the fake received, parsed.
    pub fn turns(&self) -> Vec<Value> {
        parse_lines(&self.dir.join("turns"))
    }

    /// Every `thread/start` line the fake received, parsed.
    pub fn threads(&self) -> Vec<Value> {
        parse_lines(&self.dir.join("threads"))
    }

    /// The hanging turn's grandchild PID, once written.
    pub fn grandchild(&self) -> Option<u32> {
        read_lines(&self.dir.join("grandchild"))
            .first()
            .and_then(|l| l.parse().ok())
    }

    /// Blocks until `ready` holds, at most 30 s.
    pub fn wait_for(&self, what: &str, ready: impl Fn(&FakeCli) -> bool) {
        for _ in 0..3000 {
            if ready(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("fake never reached: {what}");
    }
}

impl Drop for FakeCli {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn parse_lines(path: &Path) -> Vec<Value> {
    read_lines(path)
        .iter()
        .map(|l| serde_json::from_str(l).expect("fake recorded a JSON line"))
        .collect()
}

/// True while `pid` exists and is not a zombie.
pub fn alive(pid: u32) -> bool {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// Polls until `pid` is gone; SIGKILL lands at once, reaping may lag.
pub fn gone(pid: u32) -> bool {
    (0..300).any(|_| {
        let dead = !alive(pid);
        if !dead {
            std::thread::sleep(Duration::from_millis(10));
        }
        dead
    })
}
