//! User strategies written in Python (`<data dir>/strategies/*.py`).
//!
//! BackAxis does not include Python. When there are plugins, a helper process runs them in the
//! Python installed by the user, which needs pandas and numpy. It receives candles and parameters
//! and returns signals; everything else happens here. Helpers are reused, so an optimization does
//! not start a process per combination, and one that hangs or is cancelled is killed.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use backaxis_engine::context::Context;
use backaxis_engine::frame::Frame;
use backaxis_engine::jobs::checkpoint;
use backaxis_engine::strategies::{ExternalStrategy, Param, Params, Runner, Signals, Strategy, StrategyCtx};
use backaxis_engine::{tr, Error, Result};
use serde_json::{json, Value};

const HELPER: &str = include_str!("../plugins/helper.py");
const TEMPLATE: &str = include_str!("../plugins/template.py");
/// Interpreter to use instead of the one found in the system.
const PYTHON_VAR: &str = "BACKAXIS_PYTHON";

/// Limit of a single answer of the helper. A cancelled job does not wait for it.
const TIMEOUT: Duration = Duration::from_secs(120);
/// How often a wait looks for a cancellation.
const POLL: Duration = Duration::from_millis(50);
/// A helper without work ends after this time, which frees its memory.
const IDLE: Duration = Duration::from_secs(60);
/// Series that each helper remembers. Must match `KEEP_FRAMES` in helper.py.
const FRAMES: usize = 4;
const MAX_HELPERS: usize = 8;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Header and binary block of an answer.
type Answer = (Value, Vec<u8>);

enum Failure {
    /// The plugin raised an error; the helper is still fine.
    Plugin { kind: String, msg: String },
    /// The helper cannot be used any more.
    Broken(Error),
}

fn broken(e: impl std::fmt::Display) -> Failure {
    Failure::Broken(Error::Value(tr!("The Python plugin process ended unexpectedly ({error})", error = e)))
}

fn read_message(r: &mut impl Read) -> io::Result<Answer> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let mut header = vec![0; u32::from_le_bytes(size) as usize];
    r.read_exact(&mut header)?;
    let header: Value = serde_json::from_slice(&header)?;
    let mut block = vec![0; header["bytes"].as_u64().unwrap_or(0) as usize];
    r.read_exact(&mut block)?;
    Ok((header, block))
}

/// A running helper process.
struct Helper {
    child: Child,
    stdin: ChildStdin,
    answers: Receiver<io::Result<Answer>>,
    /// Series that the process holds, oldest first.
    frames: VecDeque<u64>,
    idle_since: Instant,
    /// Versions of Python, pandas and numpy.
    versions: Value,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The process may have ended already.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    fn start(python: &[String]) -> std::result::Result<Helper, Failure> {
        let (program, args) = python.split_first().ok_or_else(|| broken("no interpreter"))?;
        let mut command = Command::new(program);
        command.args(args).args(["-c", HELPER]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(broken)?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(broken("no pipes"));
        };
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(io::Result::ok) {
                log::info!("Plugin: {line}");
            }
        });
        let (send, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || read_answers(BufReader::new(stdout), &send));
        let (frames, idle_since) = (VecDeque::new(), Instant::now());
        let mut helper = Helper { child, stdin, answers, frames, idle_since, versions: Value::Null };
        helper.versions = helper.wait()?.0;
        Ok(helper)
    }

    fn send(&mut self, header: &Value, block: &[u8]) -> io::Result<()> {
        let text = header.to_string();
        self.stdin.write_all(&(text.len() as u32).to_le_bytes())?;
        self.stdin.write_all(text.as_bytes())?;
        self.stdin.write_all(block)?;
        self.stdin.flush()
    }

    /// Next answer, unless the time runs out or the job is cancelled.
    fn wait(&mut self) -> std::result::Result<Answer, Failure> {
        let start = Instant::now();
        loop {
            match self.answers.recv_timeout(POLL) {
                Ok(answer) => {
                    let (header, block) = answer.map_err(broken)?;
                    // The first answer reports a missing library as an error without a type.
                    return match (header["error"].as_str(), header["type"].as_str()) {
                        (Some(msg), Some(kind)) => Err(Failure::Plugin { kind: kind.into(), msg: msg.into() }),
                        _ => Ok((header, block)),
                    };
                }
                Err(RecvTimeoutError::Disconnected) => return Err(broken("closed")),
                Err(RecvTimeoutError::Timeout) => checkpoint().map_err(Failure::Broken)?,
            }
            if start.elapsed() > TIMEOUT {
                let msg = tr!("The Python plugin did not answer in {n} seconds", n = TIMEOUT.as_secs());
                return Err(Failure::Broken(Error::Value(msg)));
            }
        }
    }

    fn check(&mut self, path: &Path) -> std::result::Result<Value, Failure> {
        self.send(&json!({"op": "check", "path": path}), &[]).map_err(broken)?;
        Ok(self.wait()?.0)
    }

    fn signals(&mut self, path: &Path, df: &Frame, params: &Params) -> std::result::Result<Signals, Failure> {
        let (n, id) = (df.len(), frame_id(df));
        if !self.frames.contains(&id) {
            let mut block = Vec::with_capacity(n * 48);
            block.extend(df.ts.iter().flat_map(|t| t.to_le_bytes()));
            for column in [&df.open, &df.high, &df.low, &df.close, &df.volume] {
                block.extend(column.iter().flat_map(|x| x.to_le_bytes()));
            }
            let header = json!({"op": "frame", "frame": id, "rows": n, "bytes": block.len()});
            self.send(&header, &block).map_err(broken)?;
            self.frames.push_back(id);
            if self.frames.len() > FRAMES {
                self.frames.pop_front();
            }
        }
        self.send(&json!({"op": "signals", "path": path, "frame": id, "params": params}), &[]).map_err(broken)?;
        let (header, block) = self.wait()?;
        let mut columns = block.chunks_exact(n.max(1)).map(|c| c.iter().map(|b| *b != 0).collect::<Vec<bool>>());
        let mut next = || columns.next().unwrap_or_default();
        let (entries, exits) = (next(), next());
        let mut short = |i: usize| (header["short"][i] == true).then(&mut next);
        Ok(Signals { entries, exits, short_entries: short(0), short_exits: short(1), ..Signals::default() })
    }
}

fn read_answers(mut stdout: impl Read, send: &Sender<io::Result<Answer>>) {
    loop {
        let answer = read_message(&mut stdout);
        let ended = answer.is_err();
        if send.send(answer).is_err() || ended {
            return;
        }
    }
}

fn frame_id(df: &Frame) -> u64 {
    let mut h = DefaultHasher::new();
    df.ts.hash(&mut h);
    for column in [&df.open, &df.high, &df.low, &df.close, &df.volume] {
        for x in column {
            h.write_u64(x.to_bits());
        }
    }
    h.finish()
}

/// Commands that may start Python, the preferred first.
fn candidates() -> Vec<Vec<String>> {
    if let Ok(python) = std::env::var(PYTHON_VAR) {
        return vec![vec![python]];
    }
    let commands: &[&[&str]] = if cfg!(windows) {
        &[&["py", "-3"], &["python"], &["python3"]]
    } else if cfg!(target_os = "macos") {
        // Applications opened from the Finder do not get the PATH of the shell.
        &[
            &["python3"],
            &["/opt/homebrew/bin/python3"],
            &["/usr/local/bin/python3"],
            &["/Library/Frameworks/Python.framework/Versions/Current/bin/python3"],
        ]
    } else {
        &[&["python3"], &["python"]]
    };
    commands.iter().map(|c| c.iter().map(|s| s.to_string()).collect()).collect()
}

/// Python found in the system.
#[derive(Clone)]
enum Python {
    Ready {
        command: Vec<String>,
        versions: Value,
    },
    /// Without pandas or numpy.
    Incomplete {
        command: Vec<String>,
        versions: Value,
    },
    Missing,
}

/// The helpers of one load of the plugins.
#[derive(Default)]
struct Pool {
    command: Vec<String>,
    state: Mutex<PoolState>,
    returned: Condvar,
}

#[derive(Default)]
struct PoolState {
    idle: Vec<Helper>,
    busy: usize,
    watched: bool,
}

impl Pool {
    fn take(&self) -> std::result::Result<Helper, Failure> {
        let max = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_HELPERS));
        let mut state = lock(&self.state);
        loop {
            if let Some(helper) = state.idle.pop() {
                state.busy += 1;
                return Ok(helper);
            }
            if state.busy < max {
                state.busy += 1;
                drop(state);
                return Helper::start(&self.command).inspect_err(|_| self.release(None));
            }
            checkpoint().map_err(Failure::Broken)?;
            state = self.returned.wait_timeout(state, POLL).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn release(&self, helper: Option<Helper>) {
        let mut state = lock(&self.state);
        state.busy -= 1;
        if let Some(mut helper) = helper {
            helper.idle_since = Instant::now();
            state.idle.push(helper);
        }
        self.returned.notify_one();
    }

    fn with<T>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Helper) -> std::result::Result<T, Failure>,
    ) -> std::result::Result<T, Failure> {
        let mut helper = self.take()?;
        let out = f(&mut helper);
        self.release((!matches!(out, Err(Failure::Broken(_)))).then_some(helper));
        self.watch();
        out
    }

    /// Ends the helpers that stay idle, from a thread that lives while there are any.
    fn watch(self: &Arc<Self>) {
        if std::mem::replace(&mut lock(&self.state).watched, true) {
            return;
        }
        let pool: Weak<Pool> = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(IDLE / 10);
            let Some(pool) = pool.upgrade() else { return };
            let mut state = lock(&pool.state);
            state.idle.retain(|h| h.idle_since.elapsed() < IDLE);
            if state.idle.is_empty() && state.busy == 0 {
                state.watched = false;
                return;
            }
        });
    }
}

struct Plugin {
    path: PathBuf,
    pool: Arc<Pool>,
}

impl ExternalStrategy for Plugin {
    fn validate(&self, _: &Params) -> Result<Option<String>> {
        Ok(None)
    }

    fn version(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap_or_default()
    }

    fn signals(&self, df: &Frame, params: &Params, _: &StrategyCtx) -> Result<Signals> {
        self.pool.with(|h| h.signals(&self.path, df, params)).map_err(|e| match e {
            Failure::Broken(e) => e,
            Failure::Plugin { kind, msg } if kind == "ValueError" => Error::Value(msg),
            Failure::Plugin { kind, msg } => Error::Internal(format!("{kind}: {msg}")),
        })
    }
}

/// Why a file was not loaded.
#[derive(Clone)]
enum Problem {
    Text(String),
    /// There is no usable Python.
    Python,
}

struct Loaded {
    strategies: Vec<Strategy>,
    problems: Vec<(String, Problem)>,
    /// `None` when there are no plugins, so nobody looked for it.
    python: Option<Python>,
}

/// The plugins of a data directory. They are loaded on first use.
pub struct Plugins {
    folder: PathBuf,
    loaded: Mutex<Option<Arc<Loaded>>>,
}

fn find_python() -> (Python, Option<Helper>) {
    let mut incomplete = Python::Missing;
    for command in candidates() {
        let Ok(helper) = Helper::start(&command) else { continue };
        let versions = helper.versions.clone();
        if versions["error"].is_null() {
            return (Python::Ready { command, versions }, Some(helper));
        }
        if matches!(incomplete, Python::Missing) {
            incomplete = Python::Incomplete { command, versions };
        }
    }
    (incomplete, None)
}

impl Plugins {
    pub fn new(data_dir: &Path) -> Self {
        Plugins { folder: data_dir.join("strategies"), loaded: Mutex::new(None) }
    }

    /// Creates the folder with its template, and returns the plugin files.
    fn files(&self) -> io::Result<Vec<PathBuf>> {
        std::fs::create_dir_all(&self.folder)?;
        let template = self.folder.join("TEMPLATE.py.txt");
        if !template.exists() {
            std::fs::write(template, TEMPLATE)?;
        }
        let entries = std::fs::read_dir(&self.folder)?.flatten().map(|e| e.path());
        let mut files: Vec<PathBuf> = entries.filter(|p| p.extension().is_some_and(|e| e == "py")).collect();
        files.sort();
        Ok(files)
    }

    fn load_all(&self) -> Loaded {
        // The result is kept, so cancelling the job that needed it first must not interrupt it.
        Context { job: None, ..Context::current() }.enter(|| self.load())
    }

    fn load(&self) -> Loaded {
        let files = self.files().unwrap_or_else(|e| {
            log::warn!("Could not read the plugin folder: {e}");
            Vec::new()
        });
        let mut out = Loaded { strategies: Vec::new(), problems: Vec::new(), python: None };
        if files.is_empty() {
            return out;
        }
        let (python, helper) = find_python();
        let command = if let Python::Ready { command, .. } = &python { Some(command.clone()) } else { None };
        out.python = Some(python);
        let pool = Arc::new(Pool { command: command.clone().unwrap_or_default(), ..Pool::default() });
        lock(&pool.state).idle.extend(helper);
        for path in files {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if command.is_none() {
                out.problems.push((name, Problem::Python));
                continue;
            }
            match pool.with(|h| h.check(&path)) {
                Ok(d) => out.strategies.push(describe(&d, path, &pool)),
                Err(Failure::Plugin { kind, msg }) => {
                    out.problems.push((name, Problem::Text(format!("{kind}: {msg}"))))
                }
                Err(Failure::Broken(e)) => out.problems.push((name, Problem::Text(e.to_string()))),
            }
        }
        out
    }

    fn loaded(&self) -> Arc<Loaded> {
        lock(&self.loaded).get_or_insert_with(|| Arc::new(self.load_all())).clone()
    }

    pub fn all(&self) -> Vec<Strategy> {
        self.loaded().strategies.clone()
    }

    pub fn find(&self, id: &str) -> Option<Strategy> {
        self.loaded().strategies.iter().find(|s| s.id == id).cloned()
    }

    /// Reads the folder again. Runs in progress finish with the previous code.
    pub fn reload(&self) {
        let mut loaded = lock(&self.loaded);
        *loaded = Some(Arc::new(self.load_all()));
    }

    /// Versions of the interpreter in use, or null.
    pub fn python(&self) -> Value {
        match lock(&self.loaded).as_ref().and_then(|l| l.python.clone()) {
            Some(Python::Ready { versions, .. } | Python::Incomplete { versions, .. }) => versions,
            _ => Value::Null,
        }
    }

    pub fn status(&self) -> Value {
        let loaded = self.loaded();
        let missing = match &loaded.python {
            Some(Python::Missing) => Some(tr!(
                "Python plugins need Python 3 with pandas and numpy. Install Python from python.org, run \"python -m pip install pandas numpy\" and press Reload."
            )),
            Some(Python::Incomplete { command, versions }) => Some(tr!(
                "Python {version} was found, but it does not have pandas and numpy. Run \"{command} -m pip install pandas numpy\" and press Reload.",
                version = versions["python"].as_str().unwrap_or("?"),
                command = command.join(" ")
            )),
            _ => None,
        };
        let errors = loaded.problems.iter().map(|(file, problem)| {
            let error = match problem {
                Problem::Text(t) => t.clone(),
                Problem::Python => missing.clone().unwrap_or_default(),
            };
            json!({"file": file, "error": error})
        });
        json!({
            "folder": self.folder.to_string_lossy(),
            "loaded": loaded.strategies.iter().map(Strategy::describe).collect::<Vec<_>>(),
            "errors": errors.collect::<Vec<_>>(),
            "template": TEMPLATE,
            "python_missing": missing,
        })
    }
}

fn describe(d: &Value, path: PathBuf, pool: &Arc<Pool>) -> Strategy {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let param = |p: &Value| Param {
        key: text(&p["key"]),
        label: text(&p["label"]),
        kind: text(&p["type"]),
        default: p["default"].clone(),
        min: p["min"].clone(),
        max: p["max"].clone(),
        step: p["step"].clone(),
        options: p["options"].as_array().map(|o| o.iter().map(backaxis_engine::num::py_str).collect()),
        help: String::new(),
    };
    Strategy {
        id: format!("user:{}", path.file_stem().unwrap_or_default().to_string_lossy()),
        name: text(&d["name"]),
        category: text(&d["category"]),
        description: text(&d["description"]),
        params: d["params"].as_array().into_iter().flatten().map(param).collect(),
        needs_benchmark: false,
        source: "user",
        runner: Runner::External(Arc::new(Plugin { path, pool: pool.clone() })),
    }
}
