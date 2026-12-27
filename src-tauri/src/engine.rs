//! The local inference engine.
//!
//! Chief ships llama.cpp's `llama-server` alongside its own binary and runs it
//! as a child process on loopback. That is the whole reason for this module:
//! nobody has to install a model runtime, the installer carries it, and the
//! process lives and dies with the app.
//!
//! It also removes two things the app used to have to worry about. The context
//! window is a launch flag rather than a per-request option, so no request can
//! make the engine reload the weights; and a server that owns one model keeps
//! it resident for its lifetime, so there is no keep-alive to negotiate and no
//! warm-up to schedule — `llama-server` warms itself as it starts.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime};
use tokio::io::AsyncBufReadExt;
use tokio::process::{Child, ChildStderr, Command};
use tokio::task::JoinHandle;

use crate::key::{self, Key};
use crate::llama::{self, Health};
use crate::probe::{Machine, Tier};
use crate::weights;
use crate::{db, gpu};

/// The name the loaded model answers to.
///
/// `llama-server` serves exactly one model, so this identifies rather than
/// chooses — but pinning it means requests do not have to know the file name of
/// whatever GGUF is on disk.
pub const MODEL_ALIAS: &str = "chief";

/// How long the engine may sit unused before its memory is given back.
///
/// A resident model holds a couple of gigabytes on a machine written to have
/// three or four spare, and an app left open all day is used for minutes of it.
/// Deliberately shorter than the work-log daemon's interval, so an idle machine
/// spends most of each half hour with the memory returned rather than none of
/// it — the daemon's own pass wakes the engine and is the reason it is measured
/// in minutes rather than seconds.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How often idleness is looked at. Cheap, so the granularity costs nothing.
const IDLE_CHECK: Duration = Duration::from_secs(60);

/// Point Chief at a `llama-server` you are running yourself, instead of the one
/// it ships. Must still be loopback; the client refuses anything else.
const BASE_URL_VAR: &str = "CHIEF_LLAMA_BASE_URL";

/// Run a `llama-server` from somewhere other than beside the app binary. For
/// working on the engine itself without rebuilding the bundle.
const SERVER_VAR: &str = "CHIEF_LLAMA_SERVER";

/// Keep the model off the GPU. `off` (or `0`, `false`, `no`, `cpu`) runs the
/// engine as the CPU-only build did, for a machine whose GPU driver answers
/// wrongly rather than failing outright — the one case the fallback in
/// [`Engine::start_and_wait`] cannot see.
const GPU_VAR: &str = "CHIEF_ENGINE_GPU";

/// Let a model that reasons before it answers do so. Unset, the server is
/// started with `--reasoning-budget 0` and answers at once.
///
/// Chief's requests already send `enable_thinking: false`, which Qwen3's
/// template honours. LFM2.5 does not read it: it wrote 500 tokens of reasoning
/// before every answer and was cut off at the ceiling, so each "answer" was
/// 51 characters. The budget is the switch the server itself applies whatever
/// the template says. `on` (or `1`, `true`, `yes`) removes it, for measuring
/// what the reasoning buys.
pub(crate) const THINKING_VAR: &str = "CHIEF_ENGINE_THINKING";

/// How long to wait for a freshly spawned server to start answering before
/// giving up on it. Reading a couple of gigabytes off a cold disk is slow, and
/// the alternative to waiting is telling the user it failed when it did not.
const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// How often to ask a starting server whether it is up yet.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// How many lines of the engine's own output to keep.
///
/// llama.cpp is chatty on the way up — backends, tensor counts, chat template
/// — and the server then runs for hours, so what is kept has to be a window
/// rather than a log. Twenty lines carries a dynamic-link failure, a flag the
/// build does not know, or a model file the loader rejected, with enough of
/// what came before it to read in context.
const TAIL_LINES: usize = 20;

/// How much of any one line to keep.
///
/// Nothing the loader writes is this long. A line that runs past it has no
/// newline in it for a reason — a progress meter redrawing itself with carriage
/// returns — and keeping the whole of one would make the count above pointless.
const TAIL_LINE_CHARS: usize = 500;

/// How long to wait for the last of a dead server's output before giving up on
/// it. Long enough for a pipe to drain, short enough that a pipe something
/// else is holding open cannot delay an error the user is waiting on.
const DRAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// What can go wrong running the engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "Chief's inference engine is missing from this installation. Reinstalling should restore it."
    )]
    Missing,
    #[error("the model has not been downloaded yet.")]
    NoWeights,
    #[error("could not start the inference engine: {0}")]
    Spawn(String),
    #[error("the inference engine started but never began answering.")]
    NeverReady,
    #[error("the inference engine stopped before it could answer. {0}")]
    Stopped(String),
    #[error(transparent)]
    Client(#[from] llama::Error),
    #[error("could not work out where Chief keeps its files: {0}")]
    Paths(String),
}

impl Error {
    /// What to say about a server that died on the way up.
    ///
    /// All that has been observed at this point is that the process is gone,
    /// so that is all the message asserts; the engine's own last words carry
    /// the diagnosis. This used to name a cause instead — that the model might
    /// not fit in this machine's memory — and the report that prompted the
    /// change was somebody on macOS 12 dutifully downloading a smaller model
    /// to fix a symbol missing from a system library. A guess written as a
    /// finding is worse than no answer: it sends the reader somewhere else.
    fn stopped(last_words: Option<String>) -> Self {
        Self::Stopped(match last_words {
            Some(words) => format!("It said:\n{words}"),
            // Silence is consistent with the machine killing it for its size,
            // and with a dozen other things. Offer that, do not claim it.
            None => "It wrote nothing on the way out, so there is nothing here \
                     that says why. Too little memory for the model would do \
                     that; so would an engine this machine cannot run at all."
                .to_string(),
        })
    }
}

impl serde::Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// The last few lines the engine wrote, and nothing older.
///
/// A supervised server writes for as long as it runs, so this is deliberately
/// a fixed-size window: it is here to explain a death, not to keep a log.
#[derive(Debug, Default)]
struct Tail(VecDeque<String>);

impl Tail {
    /// Keep a line, dropping the oldest once the window is full.
    fn push(&mut self, line: &str) {
        let line = line.trim_end();

        // Blank lines are punctuation in llama.cpp's output, and a run of them
        // would push out everything actually worth quoting.
        if line.is_empty() {
            return;
        }

        let kept = match line.char_indices().nth(TAIL_LINE_CHARS) {
            Some((cut, _)) => format!("{}…", &line[..cut]),
            None => line.to_string(),
        };

        while self.0.len() >= TAIL_LINES {
            self.0.pop_front();
        }

        self.0.push_back(kept);
    }

    /// Everything kept, oldest first — or nothing, if it never said anything.
    fn text(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| {
            self.0
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

/// What the running server has told us about itself.
///
/// The stream has to be read continuously whether or not anyone wants it: a
/// pipe nobody drains fills up and stops the process writing to it. So the
/// reading is a task, and this is the pair of things that task leaves behind —
/// the window of lines it has kept, and a handle for knowing when it is done.
#[derive(Debug, Default)]
struct Output {
    tail: Arc<Mutex<Tail>>,
    reader: Mutex<Option<JoinHandle<()>>>,
}

impl Output {
    /// Start reading a freshly started server's stderr.
    ///
    /// Every line is written straight back out to Chief's own stderr. Piping
    /// the stream is what takes it away from the terminal a developer running
    /// `tauri dev` watches the model load in, and there is no reason both
    /// cannot have it — left inherited, that output reaches nobody at all in a
    /// packaged install, which is precisely where it was needed.
    fn watch(&self, stderr: ChildStderr) {
        let tail = Arc::clone(&self.tail);

        // This server's account of itself, not the last one's.
        if let Ok(mut tail) = tail.lock() {
            tail.clear();
        }

        let reader = tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stderr).lines();

            // Ends of its own accord when the pipe closes, which is when the
            // process it belongs to has gone.
            while let Ok(Some(line)) = lines.next_line().await {
                eprintln!("llama-server: {line}");

                if let Ok(mut tail) = tail.lock() {
                    tail.push(&line);
                }
            }
        });

        if let Ok(mut slot) = self.reader.lock() {
            *slot = Some(reader);
        }
    }

    /// The last thing the server said, once there is nothing more coming.
    ///
    /// A process being gone does not mean its output has been read — the pipe
    /// is drained by a task of its own, a scheduling hop behind — so the task
    /// is waited for first. That wait is the difference between quoting the
    /// engine and reporting that it said nothing, and only one of those is
    /// true.
    async fn last_words(&self) -> Option<String> {
        // Taken out from under the lock before anything is awaited: the guard
        // must not be held across a suspension point.
        let reader = self.reader.lock().ok().and_then(|mut slot| slot.take());

        if let Some(reader) = reader {
            let _ = tokio::time::timeout(DRAIN_TIMEOUT, reader).await;
        }

        self.tail.lock().ok().and_then(|tail| tail.text())
    }
}

/// The executable's name on this platform.
pub(crate) fn server_file_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// The variable this platform's loader reads to find shared libraries.
///
/// llama.cpp ships its backends as separate libraries next to the server, so
/// wherever the bundle puts them has to be on this path or the engine will not
/// start.
pub(crate) fn library_path_variable() -> &'static str {
    if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    }
}

/// Put `directories` in front of whatever the loader already searches.
pub(crate) fn library_path(directories: &[PathBuf], inherited: Option<OsString>) -> OsString {
    let mut entries: Vec<OsString> = directories.iter().map(OsString::from).collect();

    if let Some(inherited) = inherited.filter(|value| !value.is_empty()) {
        entries.push(inherited);
    }

    std::env::join_paths(entries).unwrap_or_default()
}

/// The command line the server is started with.
///
/// Kept separate from the spawning so the flags Chief actually relies on —
/// loopback only, a fixed context window, and the Jinja chat templates that
/// tool calling needs — are covered by a test rather than by hoping.
pub(crate) fn arguments(weights: &Path, port: u16, tier: Tier) -> Vec<OsString> {
    vec![
        OsString::from("--model"),
        weights.into(),
        OsString::from("--alias"),
        OsString::from(MODEL_ALIAS),
        // The engine must not be reachable from the network, only from here.
        OsString::from("--host"),
        OsString::from("127.0.0.1"),
        OsString::from("--port"),
        OsString::from(port.to_string()),
        OsString::from("--ctx-size"),
        OsString::from(tier.context_size().to_string()),
        // Reading a prompt is the slow half of a question on a CPU, and Chief puts
        // the stable parts first so that the start of one prompt is the start of
        // the next. llama.cpp reuses that start only if it still has it, and for
        // Gemma it keeps most layers' memory for a short window of recent text
        // and throws the rest away. Keeping all of it costs about 100 MB.
        //
        // Not `--cache-reuse`, which was here before and which the engine ignored
        // for Gemma, with one line in its log. It also reuses text from further
        // in, worked out against whatever the last prompt said before it. An
        // identical start is the only part that is certainly the same.
        OsString::from("--swa-full"),
        // Most of what Chief asks for repeats what it just handed over: a title,
        // a key, a time. This guesses the next few tokens from the last place
        // the same words appeared and has the model check the guess in one step,
        // which is far quicker than writing each one. The model still decides
        // every token, and there is nothing extra to download or hold.
        //
        // Sixteen, not the default of 48: a wrong guess is paid for in full, and
        // where the model rewords the lines rather than copying them the default
        // was slower than not guessing.
        OsString::from("--spec-type"),
        OsString::from("ngram-simple"),
        OsString::from("--spec-ngram-simple-size-n"),
        OsString::from("8"),
        OsString::from("--spec-ngram-simple-size-m"),
        OsString::from("16"),
        // One slot, because Chief asks one question at a time.
        //
        // llama.cpp defaults to four, and hands each request whichever slot is
        // least recently used — so consecutive questions land on different
        // slots, each with its own KV cache, and the prefix reuse the flag
        // above exists for never happens. Observed on a 2014 Mac mini: a
        // question landed on a slot that had never been used and paid 39.6 s to
        // prefill 881 tokens; the next matched only 38% of its slot's prefix
        // and paid 77.5 s for 1,430. One slot means every question meets the
        // cache the last one left.
        OsString::from("--parallel"),
        OsString::from("1"),
        // And a ceiling on what those caches may hold. The engine's own default
        // is 8192 MiB — more than twice the headroom this app is written to live
        // within, spent on top of a resident model. Left alone it would cause
        // the swapping the cache exists to avoid.
        OsString::from("--cache-ram"),
        OsString::from(tier.cache_ram_mb().to_string()),
        // The engine only notices that somebody pressed Stop between batches.
        // At its default of 2048 tokens that was 18 seconds of reading a prompt
        // nobody wanted, with the next question waiting behind it; at 512 it was
        // 5, and prompts were read at the same speed.
        OsString::from("--batch-size"),
        OsString::from("512"),
        // Tool calling goes through the model's own chat template, which
        // llama.cpp only applies in Jinja mode.
        OsString::from("--jinja"),
    ]
}

/// The flag that stops a model reasoning before it answers, from
/// [`THINKING_VAR`]. Anything but an explicit yes keeps it off.
pub(crate) fn thinking_arguments(setting: Option<&OsString>) -> Vec<OsString> {
    let allowed = setting
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "on" | "1" | "true" | "yes"
            )
        });

    if allowed {
        Vec::new()
    } else {
        vec![OsString::from("--reasoning-budget"), OsString::from("0")]
    }
}

/// What [`GPU_VAR`] says, if it says anything plain.
///
/// An unset, unreadable or unrecognised setting is no opinion, and only a plain
/// yes or no moves it: a typo should not quietly decide where the model runs.
/// It outranks both the switch in Settings and [`crate::gpu`]'s own detection,
/// which is what makes it an override for a developer rather than a setting.
fn gpu_override(setting: Option<&OsString>) -> Option<bool> {
    match setting?.to_str()?.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "false" | "no" | "cpu" => Some(false),
        "on" | "1" | "true" | "yes" | "gpu" => Some(true),
        _ => None,
    }
}

/// Where the model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// Every tensor on the CPU.
    Cpu,
    /// Whatever the engine picks for itself.
    Engine,
}

/// Decide where the model runs.
///
/// `forced` is a plain yes or no from the environment or from Settings. With
/// neither, `cpu_by_default` decides.
///
/// It is true on Windows and Linux, where the model runs on the CPU until
/// somebody asks for the graphics card. Their GPU build is Vulkan, and a
/// Vulkan driver that hangs rather than fails freezes the whole machine,
/// which no fallback sees and no trial run can avoid; an integrated GPU also
/// shares the memory the rest of the system is using. Nothing can promise a
/// driver is stable, so the default is the one that cannot involve it. Apple
/// silicon's Metal is fine.
fn place(forced: Option<bool>, cpu_by_default: bool) -> Placement {
    match forced {
        Some(true) => Placement::Engine,
        Some(false) => Placement::Cpu,
        None if cpu_by_default => Placement::Cpu,
        None => Placement::Engine,
    }
}

/// The flags that decide where the model runs.
///
/// Offloading asks for nothing, deliberately. The engine already puts every
/// layer on the GPU when there is one, and trims that to what fits in the
/// memory the device has free — `-ngl auto` and `--fit on` are its defaults. A
/// number here would override the fitting, and the right number depends on a
/// card this code has never seen. On a machine with no GPU the bundled build
/// has no device to offload to and runs on the CPU as the CPU build did; naming
/// a layer count there only earns a warning in the log.
///
/// Not offloading is `--device none`, which keeps every tensor on the CPU even
/// where a GPU backend loaded.
fn device_arguments(placement: &Placement) -> Vec<OsString> {
    match placement {
        Placement::Engine => Vec::new(),
        Placement::Cpu => vec![OsString::from("--device"), OsString::from("none")],
    }
}

/// Which directory the server has to be started in to find its backends.
///
/// llama.cpp's Windows and Linux builds load each backend — the CPU one for
/// this processor's instruction set, and Vulkan or CUDA beside it — at run time
/// rather than linking them, and look for them in exactly two places: the
/// directory the server is in, and the current directory. Not the loader path.
/// Windows puts the libraries beside the sidecar, so it finds them; a Linux
/// `.deb`, `.rpm` or AppImage puts the server in `usr/bin` and the libraries in
/// `usr/lib/Chief`, and a server started from anywhere else finds no backend at
/// all. Nothing falls back: it stops with `no backends are loaded` before it has
/// read a byte of the model.
///
/// So the first library directory that holds the CPU backend is where the
/// server runs. Nothing else it does depends on the working directory — the
/// model is passed by absolute path. macOS links its backends in, so there this
/// finds a directory and changes nothing.
pub(crate) fn backend_dir(library_dirs: &[PathBuf]) -> Option<PathBuf> {
    library_dirs
        .iter()
        .find(|dir| {
            std::fs::read_dir(dir).is_ok_and(|entries| {
                entries.filter_map(Result::ok).any(|entry| {
                    entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| name.contains("ggml-cpu"))
                })
            })
        })
        .cloned()
}

/// The `llama-server` this installation should run, if there is one.
///
/// Tauri copies a bundled sidecar next to the app binary, which covers both a
/// release install and `tauri dev`. A `llama-server` on `PATH` is the last
/// resort, so someone who already has one can work on Chief without fetching a
/// second copy.
pub(crate) fn find_server() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os(SERVER_VAR).map(PathBuf::from) {
        return configured.is_file().then_some(configured);
    }

    let beside_us = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(server_file_name())));

    if let Some(sidecar) = beside_us.filter(|path| path.is_file()) {
        return Some(sidecar);
    }

    // Nothing to resolve against a directory, so the loader searches `PATH`.
    on_path().then(|| PathBuf::from(server_file_name()))
}

/// Is there a `llama-server` on `PATH`?
fn on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };

    std::env::split_paths(&path).any(|dir| dir.join(server_file_name()).is_file())
}

/// Where this installation keeps the shared libraries the server loads.
///
/// The bundle puts them in the resource directory, and only on Windows is that
/// the directory the sidecar lands in as well — so Windows is the one platform
/// where the loader would find them unaided. macOS splits `Contents/MacOS`
/// from `Contents/Resources`; a Linux `.deb`, `.rpm` or AppImage puts the
/// sidecar in `usr/bin` and its libraries in `usr/lib/Chief`. On both of
/// those the server's own `RUNPATH=$ORIGIN` resolves to a directory none of
/// them are in, which is why the path is set explicitly here rather than left
/// to it.
pub(crate) fn library_dirs<R: Runtime>(app: &AppHandle<R>, server: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("lib"));
        candidates.push(resources);
    }

    if let Some(beside_the_server) = server.and_then(Path::parent) {
        candidates.push(beside_the_server.join("lib"));
        candidates.push(beside_the_server.to_path_buf());
    }

    // A development build runs out of the source tree, where the libraries sit
    // where `scripts/fetch-llama-server.mjs` put them and nothing has been
    // bundled yet. Compiled in only for debug builds, so no release binary
    // carries a path from the machine that built it.
    #[cfg(debug_assertions)]
    candidates.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/binaries/lib"
    )));

    candidates.retain(|dir| dir.is_dir());
    candidates.dedup();
    candidates
}

/// What became of a server this process started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChildState {
    /// Started by us and still running.
    Running,
    /// Started by us and gone.
    Exited,
    /// We never started one: an external server, or one that was already up.
    None,
}

/// A supervised `llama-server`, and everything needed to start one.
#[derive(Debug)]
pub struct Engine {
    base_url: String,
    /// What Chief locks the servers it starts with. See [`crate::key`].
    key: Key,
    server: Option<PathBuf>,
    library_dirs: Vec<PathBuf>,
    /// Where the server is started from, so it finds the backends it loads at
    /// run time. See [`backend_dir`].
    backend_dir: Option<PathBuf>,
    /// Whether a GPU has not been ruled out. True until a GPU start fails,
    /// which turns it off for the rest of this run, whatever else was chosen.
    offload: AtomicBool,
    /// What [`GPU_VAR`] said at launch, which outranks everything else.
    gpu_override: Option<bool>,
    /// What the user chose in Settings, or `None` while Chief decides.
    gpu_choice: Mutex<Option<bool>>,
    /// What the engine reported about the graphics hardware, kept for the run.
    /// Only Settings asks, so nothing pays for it at launch.
    found: Mutex<Option<String>>,
    weights: PathBuf,
    /// The model this tier runs, so the setup screen can name it and the
    /// download can fetch it without working the tier out a second time.
    model: weights::Model,
    /// What this machine qualifies for, measured once when the engine is
    /// discovered. It decides the context window and the cache ceiling the
    /// server is started with, so it is read here rather than at every launch.
    tier: Tier,
    /// Whether this process is the one that starts and stops the server. False
    /// when the user pointed Chief at their own, which is not ours to kill.
    owned: bool,
    child: Mutex<Option<Child>>,
    /// When the engine was last asked for anything. Read by the idle
    /// supervisor, which gives the memory back when nothing has wanted it for
    /// a while.
    last_used: Mutex<Instant>,
    /// How many pieces of background work are using the engine right now.
    ///
    /// `last_used` is a moment, and a moment is enough for a question, which is
    /// over in seconds. It is not enough for a work-log pass: that starts the
    /// engine once and then generates up to a summary per merged pull request,
    /// which on a small model can outlast the idle timeout — and the supervisor
    /// would then stop the engine halfway through its own daemon's work.
    /// [`Attention`](crate::agent::Attention) cannot serve here because the
    /// daemon *reads* it to stand aside for the user; raising it would make the
    /// daemon yield to itself.
    working: Arc<AtomicUsize>,
    /// Whether the stray-engine warning has already been given.
    warned_about_stray: AtomicBool,
    /// What the child has said for itself. Kept beside the handle rather than
    /// inside it because the handle is cleared the moment the process is found
    /// to have exited — which is exactly when its last words are wanted.
    output: Output,
}

impl Engine {
    /// Work out what this installation has to run and where it keeps things.
    pub fn discover<R: Runtime>(app: &AppHandle<R>) -> Result<Self, Error> {
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|error| Error::Paths(error.to_string()))?;

        let external = std::env::var(BASE_URL_VAR)
            .ok()
            .filter(|url| !url.is_empty());
        let owned = external.is_none();
        let base_url =
            external.unwrap_or_else(|| format!("http://127.0.0.1:{}", llama::DEFAULT_PORT));

        let server = owned.then(find_server).flatten();

        let tier = Tier::for_machine(Machine::detect());
        let model = weights::for_tier(tier);

        let library_dirs = library_dirs(app, server.as_deref());

        let key = Key::load_or_create(&data_dir);

        Ok(Self {
            base_url,
            key,
            backend_dir: backend_dir(&library_dirs),
            library_dirs,
            offload: AtomicBool::new(true),
            gpu_override: gpu_override(std::env::var_os(GPU_VAR).as_ref()),
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            server,
            weights: model.path(&data_dir),
            tier,
            model,
            owned,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        })
    }

    /// What the servers Chief starts are locked with.
    pub(crate) fn key(&self) -> &Key {
        &self.key
    }

    /// A client this engine will answer. A server the user runs themselves is
    /// not sent the key: it is not Chief's to lock, and has no use for it.
    pub fn client(&self) -> Result<llama::Client, llama::Error> {
        if self.owned {
            llama::Client::with_key(&self.base_url, &self.key)
        } else {
            llama::Client::with_base_url(&self.base_url)
        }
    }

    /// Where the model file belongs on this machine.
    /// The model this machine runs, for naming it and for fetching it.
    #[must_use]
    pub fn model(&self) -> weights::Model {
        self.model
    }

    /// What this machine qualified for.
    #[must_use]
    pub fn tier(&self) -> Tier {
        self.tier
    }

    pub fn weights(&self) -> &Path {
        &self.weights
    }

    /// Whether the weights have been downloaded.
    pub fn has_weights(&self) -> bool {
        self.weights.is_file()
    }

    /// Whether there is a `llama-server` for this process to run.
    ///
    /// True when the user is running their own: there is nothing missing from
    /// the installation, it is simply not ours to start.
    pub fn is_available(&self) -> bool {
        !self.owned || self.server.is_some()
    }

    /// Whether this platform keeps the model on the CPU until asked.
    const CPU_BY_DEFAULT: bool = !cfg!(target_os = "macos");

    /// What Settings, or the environment, forces: a plain yes or no.
    fn forced(&self) -> Option<bool> {
        self.gpu_override.or(*self
            .gpu_choice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// What the engine reports about this machine's graphics, asked once, for
    /// Settings to show. Nothing is decided from it: a server that cannot be
    /// asked just leaves the sentence out.
    async fn describe_graphics(&self) -> Option<String> {
        let known = self
            .found
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        if known.is_some() {
            return known;
        }

        let server = self.server.as_ref()?;
        let devices = gpu::list(server, self.backend_dir.as_deref(), &self.library_dirs).await?;
        let found = gpu::describe(&devices);

        *self
            .found
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(found.clone());

        Some(found)
    }

    /// Where the model runs, as it would be started now.
    fn placement(&self) -> Placement {
        if !self.offload.load(Ordering::SeqCst) {
            return Placement::Cpu;
        }

        place(self.forced(), Self::CPU_BY_DEFAULT)
    }

    /// Record the user's choice from Settings and apply it: the running server
    /// is stopped, and the next start uses the new one.
    ///
    /// A choice made after a GPU start failed gives the GPU another go, because
    /// the person who made it has just said what they want.
    pub fn choose_gpu(&self, choice: Option<bool>) {
        self.set_gpu_choice(choice);
        self.offload.store(true, Ordering::SeqCst);
        self.stop();
    }

    /// Record the stored choice at launch, without touching the server.
    pub(crate) fn set_gpu_choice(&self, choice: Option<bool>) {
        *self
            .gpu_choice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = choice;
    }

    /// What Settings shows about where the model runs.
    pub async fn gpu_status(&self, chosen: Option<bool>) -> gpu::Status {
        // Only where the default is the CPU is there anything to tell the
        // person about what they would be switching on.
        let summary = if Self::CPU_BY_DEFAULT {
            self.describe_graphics().await
        } else {
            None
        };

        gpu::Status {
            use_gpu: self.placement() != Placement::Cpu,
            chosen,
            overridden: self.gpu_override.is_some(),
            summary,
        }
    }

    /// Start the engine unless it is already answering.
    ///
    /// Safe to call as often as you like: a server that is up, one this process
    /// already started, and one the user is running themselves are all left
    /// alone.
    pub async fn ensure_running(&self, client: &llama::Client) -> Result<(), Error> {
        // Anything that wants the engine counts as use, whether or not it ends
        // up starting it — otherwise a busy hour of answered questions would
        // look idle to the supervisor below.
        self.touch();

        if !self.owned {
            return Ok(());
        }

        if client.health().await != Health::Down {
            // Something is answering on our port that this process did not
            // start. Almost always our own engine, orphaned by a crash or a
            // force-quit: `RunEvent::Exit` never ran, so nothing killed it, and
            // the health check above means we will now never start one either.
            //
            // It is not killed, because a server the user is running themselves
            // looks identical from here and is not ours to take. But it is said
            // once, because the consequence is otherwise invisible: the idle
            // supervisor holds no handle for it, so its memory is never given
            // back for as long as this installation runs.
            if self.child_state() == ChildState::None {
                self.warn_once_about_the_stray();
            }

            return Ok(());
        }

        if self.child_state() == ChildState::Running {
            // Started, but not answering yet — it is still reading the weights.
            return Ok(());
        }

        if !self.has_weights() {
            return Err(Error::NoWeights);
        }

        let server = self.server.as_ref().ok_or(Error::Missing)?;
        let port = self.port();

        let mut command = Command::new(server);
        command
            .args(arguments(&self.weights, port, self.tier))
            .args(thinking_arguments(std::env::var_os(THINKING_VAR).as_ref()))
            .args(device_arguments(&self.placement()))
            .env(key::VARIABLE, self.key.expose())
            .stdin(Stdio::null())
            // Read rather than inherited. A server that dies on the way up says
            // why on this stream, and inherited it goes to whatever terminal
            // launched the app — which for anyone running an installed copy is
            // nowhere, leaving Chief to report an exit it cannot explain.
            .stderr(Stdio::piped())
            // Outlives a panic in this process only for as long as it takes the
            // runtime to reap it; the app also stops it explicitly on exit.
            .kill_on_drop(true);

        if let Some(dir) = &self.backend_dir {
            command.current_dir(dir);
        }

        if !self.library_dirs.is_empty() {
            let variable = library_path_variable();
            command.env(
                variable,
                library_path(&self.library_dirs, std::env::var_os(variable)),
            );
        }

        #[cfg(windows)]
        {
            // Without this, a console window flashes up behind the app.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command
            .spawn()
            .map_err(|error| Error::Spawn(error.to_string()))?;

        if let Some(stderr) = child.stderr.take() {
            self.output.watch(stderr);
        }

        if let Ok(mut slot) = self.child.lock() {
            *slot = Some(child);
        }

        Ok(())
    }

    /// Start the engine and wait until it can answer.
    ///
    /// Used where the caller is about to tell the user whether it worked, so
    /// "starting" is not a useful thing to report back.
    pub async fn start_and_wait(&self, client: &llama::Client) -> Result<(), Error> {
        self.ensure_running(client).await?;

        let mut deadline = std::time::Instant::now() + START_TIMEOUT;

        loop {
            if client.health().await == Health::Ready {
                return Ok(());
            }

            // A server we started that is no longer there is never going to
            // answer, and whatever killed it did so in seconds. Waiting out the
            // timeout would only delay saying so — and it did say why.
            if self.child_state() == ChildState::Exited {
                let last_words = self.output.last_words().await;

                // Unless it was the GPU that killed it. A driver that crashes
                // on the way up, or a card too small for even the fitted share
                // of the model, would otherwise leave a machine that ran Chief
                // on its CPU yesterday unable to run it at all. So once, and for
                // the rest of this run, the engine is started again with the
                // GPU left out; if that dies too, it is that death which is
                // reported, since it has nothing to do with the GPU.
                //
                // Only if it was on the GPU: an engine that was already on
                // the CPU has nothing to fall back to, and starting it again
                // the same way would only repeat the wait.
                if self.placement() != Placement::Cpu && self.offload.swap(false, Ordering::SeqCst)
                {
                    eprintln!(
                        "the inference engine stopped on the way up; starting it again \
                         on the CPU alone. It said:\n{}",
                        last_words.as_deref().unwrap_or("nothing")
                    );

                    self.ensure_running(client).await?;
                    deadline = std::time::Instant::now() + START_TIMEOUT;
                    continue;
                }

                return Err(Error::stopped(last_words));
            }

            if std::time::Instant::now() >= deadline {
                return Err(Error::NeverReady);
            }

            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Whether a server this process started is up right now.
    ///
    /// Only a question about *our* child: a server the user runs themselves is
    /// never stopped, so it is always considered up.
    #[must_use]
    pub fn is_running(&self) -> bool {
        !self.owned || self.child_state() == ChildState::Running
    }

    /// Say once that something else is serving our port.
    ///
    /// Once, rather than on every question and every daemon pass, which is what
    /// makes it worth a flag rather than a bare `eprintln!`.
    fn warn_once_about_the_stray(&self) {
        if self.warned_about_stray.swap(true, Ordering::SeqCst) {
            return;
        }

        eprintln!(
            "an inference engine is already answering at {} that Chief did not start. \
             Chief will use it, but cannot stop it when it goes idle, so its memory \
             stays held. Quit anything else serving that address and restart Chief to \
             have it manage its own.",
            self.base_url
        );
    }

    /// Hold the engine open for as long as the guard lives.
    ///
    /// For background work that runs longer than the idle timeout. The engine
    /// is not stopped while any guard is alive, whatever the clock says.
    pub fn working(&self) -> Working {
        self.working.fetch_add(1, Ordering::SeqCst);

        Working(Arc::clone(&self.working))
    }

    /// Is anything holding the engine open?
    fn is_working(&self) -> bool {
        self.working.load(Ordering::SeqCst) > 0
    }

    /// Note that something wanted the engine just now.
    pub fn touch(&self) {
        if let Ok(mut last) = self.last_used.lock() {
            *last = Instant::now();
        }
    }

    /// How long the engine has gone unwanted.
    fn idle_for(&self) -> Duration {
        self.last_used
            .lock()
            .map_or(Duration::ZERO, |last| last.elapsed())
    }

    /// Give the memory back if nothing has wanted the engine for a while.
    ///
    /// Returns whether it stopped anything, which is what the test asserts on.
    /// A server the user is running themselves is never stopped, and neither is
    /// one that is still being waited on: `waiting` is the caller's answer to
    /// "is somebody owed an answer right now", which the supervisor takes from
    /// [`crate::agent::Attention`].
    fn stop_if_idle(&self, waiting: bool, timeout: Duration) -> bool {
        if !self.owned || waiting || self.is_working() || self.idle_for() < timeout {
            return false;
        }

        if self.child_state() != ChildState::Running {
            return false;
        }

        self.stop();
        true
    }

    /// Stop the server this process started. A server the user is running
    /// themselves is left alone.
    pub fn stop(&self) {
        let Ok(mut slot) = self.child.lock() else {
            return;
        };

        if let Some(child) = slot.as_mut() {
            // Sending the signal is all that can be done synchronously, and it
            // is all that is needed: the process is going away with us.
            let _ = child.start_kill();
        }

        *slot = None;
    }

    /// What became of the server this process started.
    ///
    /// Reading it clears a handle whose process has gone, so nothing tries to
    /// reuse it — which means [`ChildState::Exited`] is reported once, to
    /// whoever asks first.
    fn child_state(&self) -> ChildState {
        let Ok(mut slot) = self.child.lock() else {
            return ChildState::None;
        };

        match slot.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => ChildState::Running,
                // Exited, or unknowable — either way there is nothing to reuse.
                Ok(Some(_)) | Err(_) => {
                    *slot = None;
                    ChildState::Exited
                }
            },
            None => ChildState::None,
        }
    }

    fn port(&self) -> u16 {
        reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.port())
            .unwrap_or(llama::DEFAULT_PORT)
    }
}

/// Engines for the tests of code that is handed one.
#[cfg(test)]
impl Engine {
    /// One with no child process and nothing to start.
    pub(crate) fn stopped() -> Self {
        Self {
            base_url: "http://127.0.0.1:11435".to_string(),
            key: Key::generate(),
            server: None,
            library_dirs: Vec::new(),
            backend_dir: None,
            offload: AtomicBool::new(true),
            gpu_override: None,
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            weights: PathBuf::from("/models/model.gguf"),
            tier: Tier::Standard,
            model: weights::GEMMA,
            owned: true,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        }
    }

    /// One somebody else started, so all there is to do is ask it.
    pub(crate) fn already_running(tier: Tier) -> Self {
        let mut engine = Self::stopped();
        engine.tier = tier;
        engine.owned = false;
        engine
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the engine in the background, so the window does not wait for a
/// couple of gigabytes to come off disk.
///
/// Failure is expected and reported rather than raised: on a fresh machine the
/// model has not been downloaded yet, which is what the setup screen is for.
/// Background work in flight. While one of these is alive the engine is not
/// stopped for being idle, however long the work takes.
pub struct Working(Arc<AtomicUsize>);

impl Drop for Working {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Watch for the engine going unused, and give its memory back when it does.
///
/// Chief runs `llama-server` as a child process, which means stopping it
/// returns every byte it held — the whole benefit of a separate process, and
/// one the app was not using: the model stayed resident for the life of the
/// window whether or not anybody asked it anything.
///
/// Nothing here has to wake it again. [`Engine::ensure_running`] is idempotent
/// and is called on the way into a question and on the way into a work-log
/// pass, so the next thing that wants the engine starts it.
pub fn supervise<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();

    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(IDLE_CHECK).await;

            let engine = app.state::<Engine>();
            let waiting = app.state::<crate::agent::Attention>().is_engaged();

            engine.stop_if_idle(waiting, IDLE_TIMEOUT);
        }
    });
}

pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();

    tauri::async_runtime::spawn(async move {
        let engine = app.state::<Engine>();
        let client = app.state::<llama::Client>();

        // Before the first start, so a choice made in Settings last time is
        // the one the model is started under.
        match db::pool(&app).await {
            Ok(pool) => match gpu::stored(&pool).await {
                Ok(choice) => engine.set_gpu_choice(choice),
                Err(error) => eprintln!("the graphics setting could not be read: {error}"),
            },
            Err(error) => eprintln!("the graphics setting could not be read: {error}"),
        }

        if let Err(error) = engine.ensure_running(client.inner()).await {
            eprintln!("the inference engine did not start: {error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_engine_on_loopback() {
        let arguments = arguments(Path::new("/models/model.gguf"), 11435, Tier::Standard);
        let rendered: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        let host = rendered
            .iter()
            .position(|argument| argument == "--host")
            .expect("the host should be pinned");
        assert_eq!(rendered[host + 1], "127.0.0.1");
    }

    #[test]
    fn fixes_the_context_window_when_the_server_starts() {
        let arguments = arguments(Path::new("/models/model.gguf"), 11435, Tier::Standard);
        let rendered: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        let size = rendered
            .iter()
            .position(|argument| argument == "--ctx-size")
            .expect("the context size should be set");
        assert_eq!(
            rendered[size + 1],
            Tier::Standard.context_size().to_string()
        );
    }

    #[test]
    fn the_window_follows_the_tier_rather_than_a_single_number() {
        let render = |tier| {
            arguments(Path::new("/models/model.gguf"), 11435, tier)
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };

        let value_after = |rendered: &[String], flag: &str| {
            let at = rendered
                .iter()
                .position(|argument| argument == flag)
                .unwrap_or_else(|| panic!("{flag} should be set"));
            rendered[at + 1].clone()
        };

        let standard = render(Tier::Standard);
        let light = render(Tier::Light);

        // Tied to the tier rather than to a literal, so a hard-coded window
        // fails here even if somebody hard-codes the one this tier happens to
        // want. D7 makes the window a per-tier decision and this is what keeps
        // it one.
        assert_eq!(
            value_after(&standard, "--ctx-size"),
            Tier::Standard.context_size().to_string()
        );
        assert_eq!(
            value_after(&light, "--ctx-size"),
            Tier::Light.context_size().to_string()
        );
        assert_eq!(value_after(&standard, "--ctx-size"), "8192");
        assert_eq!(value_after(&light, "--ctx-size"), "4096");

        // The machine that gets the smaller model gets the smaller cache for
        // the same reason, and neither may reach the engine's own 8192 MiB
        // default — which is more memory than this app is written to use in
        // total, spent on top of a resident model.
        let standard_cache: u32 = value_after(&standard, "--cache-ram")
            .parse()
            .expect("the cache ceiling should be a number");
        let light_cache: u32 = value_after(&light, "--cache-ram")
            .parse()
            .expect("the cache ceiling should be a number");

        assert!(standard_cache < 8192, "got {standard_cache} MiB");
        assert!(light_cache < standard_cache);
    }

    #[test]
    fn lets_a_repeated_prompt_start_be_reused_and_nothing_else() {
        // Reading the prompt is most of what a question costs on a CPU, and for
        // Gemma llama.cpp rereads all of it unless the whole window is kept.
        for tier in [Tier::Standard, Tier::Light] {
            let arguments = arguments(Path::new("/models/model.gguf"), 11435, tier);

            assert!(
                arguments.iter().any(|argument| argument == "--swa-full"),
                "{tier:?} would read every prompt from its first word"
            );
            // Text from the middle of an earlier prompt was worked out against
            // that prompt, so it is not the same thing as reading it again.
            assert!(!arguments.iter().any(|argument| argument == "--cache-reuse"));
        }
    }

    #[test]
    fn reads_in_batches_small_enough_to_be_stopped() {
        for tier in [Tier::Light, Tier::Standard] {
            let arguments = arguments(Path::new("/models/model.gguf"), 11435, tier);
            let at = arguments
                .iter()
                .position(|argument| argument == "--batch-size")
                .expect("the batch size should be stated rather than defaulted");
            let batch: u32 = arguments[at + 1]
                .to_string_lossy()
                .parse()
                .expect("the batch size should be a number");

            assert!(
                batch <= 512,
                "{tier:?} would keep reading a stopped question's prompt"
            );
        }
    }

    #[test]
    fn keeps_every_question_on_one_slot_so_the_reuse_is_reachable() {
        // `--swa-full` is worth nothing if consecutive questions land on
        // different slots: llama.cpp defaults to four and picks the least
        // recently used, so each question meets a cache belonging to some
        // other conversation. Chief asks one question at a time, so one slot
        // is both the truth and what makes the flag above pay.
        for tier in [Tier::Standard, Tier::Light] {
            let rendered: Vec<String> = arguments(Path::new("/models/model.gguf"), 11435, tier)
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();

            let at = rendered
                .iter()
                .position(|argument| argument == "--parallel")
                .expect("the slot count should be stated rather than defaulted");

            assert_eq!(rendered[at + 1], "1", "{tier:?} should run one slot");
        }
    }

    #[test]
    fn asks_for_the_templates_that_tool_calling_needs() {
        let arguments = arguments(Path::new("/models/model.gguf"), 11435, Tier::Standard);

        assert!(
            arguments.iter().any(|argument| argument == "--jinja"),
            "without --jinja the model cannot call tools: {arguments:?}"
        );
    }

    #[test]
    fn serves_the_model_under_the_name_requests_use() {
        let arguments = arguments(Path::new("/models/model.gguf"), 11435, Tier::Standard);
        let rendered: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        let alias = rendered
            .iter()
            .position(|argument| argument == "--alias")
            .expect("the model should be aliased");
        assert_eq!(rendered[alias + 1], MODEL_ALIAS);

        let model = rendered
            .iter()
            .position(|argument| argument == "--model")
            .expect("the weights should be named");
        assert_eq!(rendered[model + 1], "/models/model.gguf");
    }

    #[test]
    fn starts_the_server_on_the_port_the_client_will_use() {
        let arguments = arguments(Path::new("/models/model.gguf"), 4242, Tier::Standard);
        let rendered: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        let port = rendered
            .iter()
            .position(|argument| argument == "--port")
            .expect("the port should be set");
        assert_eq!(rendered[port + 1], "4242");
    }

    #[test]
    fn looks_in_the_bundles_own_directories_before_the_systems() {
        let ours = vec![PathBuf::from("/opt/chief/lib"), PathBuf::from("/opt/chief")];
        let combined = library_path(&ours, Some(OsString::from("/usr/lib")));
        let searched: Vec<PathBuf> = std::env::split_paths(&combined).collect();

        assert_eq!(
            searched,
            [
                PathBuf::from("/opt/chief/lib"),
                PathBuf::from("/opt/chief"),
                PathBuf::from("/usr/lib"),
            ]
        );
    }

    #[test]
    fn copes_with_a_loader_path_that_is_not_set() {
        let ours = vec![PathBuf::from("/opt/chief/lib")];
        let combined = library_path(&ours, None);
        let searched: Vec<PathBuf> = std::env::split_paths(&combined).collect();

        assert_eq!(searched, [PathBuf::from("/opt/chief/lib")]);
    }

    #[test]
    fn takes_only_a_plain_yes_or_no_from_the_environment() {
        assert_eq!(gpu_override(None), None);

        for neither in ["", "of", "onn", "maybe"] {
            assert_eq!(
                gpu_override(Some(&OsString::from(neither))),
                None,
                "{neither:?} is no opinion"
            );
        }

        for no in ["off", "OFF", " 0 ", "false", "no", "cpu"] {
            assert_eq!(
                gpu_override(Some(&OsString::from(no))),
                Some(false),
                "{no:?}"
            );
        }

        for yes in ["on", "ON", " 1 ", "true", "yes", "gpu"] {
            assert_eq!(
                gpu_override(Some(&OsString::from(yes))),
                Some(true),
                "{yes:?}"
            );
        }
    }

    #[test]
    fn keeps_the_model_on_the_cpu_until_asked_where_the_default_is_the_cpu() {
        assert_eq!(place(None, true), Placement::Cpu);
        assert_eq!(place(Some(true), true), Placement::Engine);
        assert_eq!(place(Some(false), true), Placement::Cpu);
    }

    /// The default is the guard: a Windows or Linux machine that has not been
    /// asked anything must not be started on its graphics driver.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn starts_on_the_cpu_when_nobody_has_said_otherwise() {
        let engine = engine_that_dies_at_once(&scratch("cpu-default"), None);

        assert_eq!(engine.placement(), Placement::Cpu);
        assert_eq!(
            device_arguments(&engine.placement()),
            [OsString::from("--device"), OsString::from("none")]
        );

        engine.set_gpu_choice(Some(true));
        assert_eq!(engine.placement(), Placement::Engine);

        engine.set_gpu_choice(None);
        assert_eq!(engine.placement(), Placement::Cpu);
    }

    #[test]
    fn leaves_the_choice_to_the_engine_where_the_default_is_the_gpu() {
        assert_eq!(place(None, false), Placement::Engine);
        assert_eq!(place(Some(true), false), Placement::Engine);
        assert_eq!(place(Some(false), false), Placement::Cpu);
    }

    #[test]
    fn leaves_the_layer_count_to_the_engine_when_the_gpu_is_allowed() {
        // `-ngl auto` with `--fit on` is the engine's default and the only
        // setting that is right for a card nobody here has seen. Any flag at
        // all would be a number chosen without it.
        assert!(device_arguments(&Placement::Engine).is_empty());

        let everything = [
            arguments(Path::new("/models/model.gguf"), 11435, Tier::Standard),
            device_arguments(&Placement::Engine),
        ]
        .concat();
        for flag in ["-ngl", "--gpu-layers", "--n-gpu-layers", "--fit"] {
            assert!(
                !everything.iter().any(|argument| argument == flag),
                "{flag} would override the engine's own fitting: {everything:?}"
            );
        }
    }

    #[test]
    fn stops_a_model_reasoning_before_it_answers_unless_told_to() {
        let off = [OsString::from("--reasoning-budget"), OsString::from("0")];

        assert_eq!(thinking_arguments(None), off);
        assert_eq!(thinking_arguments(Some(&OsString::from("off"))), off);
        // A typo must not quietly turn minutes of reasoning back on.
        assert_eq!(thinking_arguments(Some(&OsString::from("onn"))), off);
        assert!(thinking_arguments(Some(&OsString::from("ON"))).is_empty());
        assert!(thinking_arguments(Some(&OsString::from("true"))).is_empty());
    }

    #[test]
    fn keeps_every_tensor_on_the_cpu_when_the_gpu_is_not() {
        assert_eq!(
            device_arguments(&Placement::Cpu),
            [OsString::from("--device"), OsString::from("none")]
        );
    }

    #[test]
    fn starts_the_server_where_its_backends_are() {
        let root = scratch("backend-dir");
        let empty = root.join("resources");
        let with_backends = root.join("lib");
        let also = root.join("later");
        for dir in [&empty, &with_backends, &also] {
            std::fs::create_dir_all(dir).expect("should create the directory");
        }
        std::fs::write(empty.join("libllama.so"), b"").expect("should write");
        std::fs::write(with_backends.join("libggml-cpu-haswell.so"), b"").expect("should write");
        std::fs::write(also.join("ggml-cpu-x64.dll"), b"").expect("should write");

        // The first directory holding a backend, in the order the loader path
        // searches them — not merely the first directory.
        assert_eq!(
            backend_dir(&[empty.clone(), with_backends.clone(), also.clone()]),
            Some(with_backends.clone())
        );
        assert_eq!(backend_dir(std::slice::from_ref(&also)), Some(also));
        assert_eq!(backend_dir(std::slice::from_ref(&empty)), None);
        assert_eq!(backend_dir(&[root.join("missing")]), None);

        std::fs::remove_dir_all(&root).expect("should clean up");
    }

    #[test]
    fn an_engine_nobody_has_used_is_not_stopped_before_its_time() {
        let engine = Engine::stopped();

        assert!(
            !engine.stop_if_idle(false, Duration::from_secs(600)),
            "a fresh engine has not been idle for ten minutes"
        );
    }

    #[test]
    fn the_stray_engine_warning_is_given_once_and_not_on_every_question() {
        // ensure_running is called on the way into every question and every
        // daemon pass. A warning without this flag would be printed on all of
        // them.
        let engine = Engine::stopped();

        assert!(!engine.warned_about_stray.load(Ordering::SeqCst));

        engine.warn_once_about_the_stray();
        assert!(engine.warned_about_stray.load(Ordering::SeqCst));

        // The second call is a no-op; what is asserted is that the flag latches
        // rather than toggling.
        engine.warn_once_about_the_stray();
        assert!(engine.warned_about_stray.load(Ordering::SeqCst));
    }

    #[test]
    fn work_in_flight_holds_the_engine_open_however_long_it_takes() {
        // The case this exists for: a work-log pass is one model call per
        // merged pull request and then a brief. On a small model that runs
        // past the idle timeout, and stopping the engine halfway through the
        // daemon's own work makes every pass from then on die at the same
        // place. Attention cannot serve here — the daemon reads it to stand
        // aside for the user, so raising it would make the daemon yield to
        // itself.
        let engine = Engine::stopped();
        let working = engine.working();

        assert!(
            !engine.stop_if_idle(false, Duration::ZERO),
            "the engine must stay up while background work holds it"
        );

        drop(working);

        // And once the work is done it is idle again like anything else. There
        // is no child here, so nothing is stopped — what is being asserted is
        // that the guard no longer refuses on its own account.
        assert!(!engine.is_working(), "the guard should have been released");
    }

    #[test]
    fn two_pieces_of_work_both_have_to_finish() {
        let engine = Engine::stopped();

        let first = engine.working();
        let second = engine.working();

        drop(first);
        assert!(engine.is_working(), "the second is still holding it");

        drop(second);
        assert!(!engine.is_working());
    }

    #[test]
    fn an_engine_still_being_waited_on_is_left_alone() {
        let engine = Engine::stopped();

        // Idle by the clock, but somebody is owed an answer: a question that
        // takes longer than the timeout must not have the engine pulled out
        // from under it.
        assert!(
            !engine.stop_if_idle(true, Duration::ZERO),
            "the engine must not be stopped while a question is in flight"
        );
    }

    #[test]
    fn a_server_the_user_runs_themselves_is_never_stopped() {
        let mut engine = Engine::stopped();
        engine.owned = false;

        assert!(
            !engine.stop_if_idle(false, Duration::ZERO),
            "an engine Chief did not start is not Chief's to stop"
        );
    }

    #[test]
    fn asking_for_the_engine_counts_as_using_it() {
        let engine = Engine::stopped();
        std::thread::sleep(Duration::from_millis(20));

        let before = engine.idle_for();
        engine.touch();

        assert!(
            engine.idle_for() < before,
            "touching should reset how long the engine has gone unwanted"
        );
    }

    #[test]
    fn nothing_was_started_before_anything_starts_it() {
        let engine = Engine {
            base_url: "http://127.0.0.1:11435".to_string(),
            key: Key::generate(),
            server: None,
            library_dirs: Vec::new(),
            backend_dir: None,
            offload: AtomicBool::new(true),
            gpu_override: None,
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            weights: PathBuf::from("/models/model.gguf"),
            tier: Tier::Standard,
            model: weights::GEMMA,
            owned: true,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        };

        assert_eq!(engine.child_state(), ChildState::None);
    }

    #[test]
    fn reads_the_port_out_of_the_address_the_client_will_use() {
        let engine = Engine {
            base_url: "http://127.0.0.1:8080".to_string(),
            key: Key::generate(),
            server: None,
            library_dirs: Vec::new(),
            backend_dir: None,
            offload: AtomicBool::new(true),
            gpu_override: None,
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            weights: PathBuf::from("/models/model.gguf"),
            tier: Tier::Standard,
            model: weights::GEMMA,
            owned: false,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        };

        assert_eq!(engine.port(), 8080);
    }

    #[test]
    fn falls_back_to_the_default_port_when_the_address_names_none() {
        let engine = Engine {
            base_url: "http://localhost".to_string(),
            key: Key::generate(),
            server: None,
            library_dirs: Vec::new(),
            backend_dir: None,
            offload: AtomicBool::new(true),
            gpu_override: None,
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            weights: PathBuf::from("/models/model.gguf"),
            tier: Tier::Standard,
            model: weights::GEMMA,
            owned: false,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        };

        assert_eq!(engine.port(), llama::DEFAULT_PORT);
    }

    #[test]
    fn names_the_executable_the_way_this_platform_does() {
        let name = server_file_name();

        if cfg!(windows) {
            assert_eq!(name, "llama-server.exe");
        } else {
            assert_eq!(name, "llama-server");
        }
    }

    #[test]
    fn says_nothing_about_an_engine_that_said_nothing() {
        let tail = Tail::default();

        assert_eq!(tail.text(), None, "there is nothing to quote");

        // And the error made from that admits it rather than picking a cause.
        let reported = Error::stopped(tail.text()).to_string();
        assert!(
            reported.contains("wrote nothing"),
            "silence is the finding, and should be reported as one: {reported}"
        );
    }

    #[test]
    fn keeps_the_last_words_and_drops_the_older_ones() {
        let mut tail = Tail::default();

        // Twice the window, so the first half has to go.
        for line in 0..TAIL_LINES * 2 {
            tail.push(&format!("line {line}"));
        }

        let text = tail.text().expect("should have kept something");
        let lines: Vec<&str> = text.lines().collect();

        assert_eq!(lines.len(), TAIL_LINES, "the window is a fixed size");
        assert_eq!(lines.first(), Some(&"line 20"));
        assert_eq!(
            lines.last(),
            Some(&"line 39"),
            "what the engine said last is the part that explains it"
        );
    }

    #[test]
    fn does_not_let_one_line_stand_in_for_the_whole_window() {
        let mut tail = Tail::default();

        // A progress meter redrawing itself with carriage returns arrives as a
        // single line with no end to it.
        tail.push(&"=".repeat(TAIL_LINE_CHARS * 10));
        tail.push("dyld: Symbol not found");

        let text = tail.text().expect("should have kept something");

        assert!(
            text.chars().count() < TAIL_LINE_CHARS * 2,
            "a line without a newline in it must not defeat the bound: {} characters kept",
            text.chars().count()
        );
        assert!(
            text.contains("dyld: Symbol not found"),
            "and the truncation must not cost the line that matters: {text}"
        );
    }

    #[test]
    fn does_not_spend_the_window_on_blank_lines() {
        let mut tail = Tail::default();

        tail.push("ggml_backend_load_best: failed to load");
        for _ in 0..TAIL_LINES * 2 {
            tail.push("");
            tail.push("   ");
        }

        assert_eq!(
            tail.text().as_deref(),
            Some("ggml_backend_load_best: failed to load"),
            "llama.cpp punctuates with blank lines; they are not what it said"
        );
    }

    #[test]
    fn starts_again_for_each_server_it_watches() {
        let mut tail = Tail::default();

        tail.push("the last attempt's complaint");
        tail.clear();

        assert_eq!(
            tail.text(),
            None,
            "a new server's silence must not be reported as the old one's words"
        );
    }

    /// A directory of this test's own, so two tests cleaning up after
    /// themselves cannot take each other's files.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chief-engine-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("should create a scratch directory");
        dir
    }

    /// A loopback address with nothing behind it, so a health check can only
    /// fail. Asked of the operating system rather than picked, so a real
    /// `llama-server` on the usual port cannot make this test pass.
    fn address_nothing_is_serving() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("should bind a port");
        let port = listener
            .local_addr()
            .expect("a bound listener has an address")
            .port();
        drop(listener);
        format!("http://127.0.0.1:{port}")
    }

    /// A stand-in for `llama-server` that dies the way a real one does when the
    /// machine cannot run it: whatever it has to say on stderr, no port opened,
    /// and gone in milliseconds.
    #[cfg(unix)]
    fn stand_in_server(dir: &Path, complaint: Option<&str>) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let script = match complaint {
            Some(complaint) => format!("#!/bin/sh\necho '{complaint}' >&2\nexit 1\n"),
            None => "#!/bin/sh\nexit 1\n".to_string(),
        };

        let path = dir.join("llama-server");
        std::fs::write(&path, script).expect("should write the stand-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("should make the stand-in executable");
        path
    }

    /// An engine whose server exits before it can answer, and whose client will
    /// find nothing listening where it looks.
    #[cfg(unix)]
    fn engine_that_dies_at_once(dir: &Path, complaint: Option<&str>) -> Engine {
        // Only that the file is there matters; the stand-in never opens it.
        let weights = dir.join("model.gguf");
        std::fs::write(&weights, b"GGUF").expect("should write the stand-in weights");

        Engine {
            base_url: address_nothing_is_serving(),
            key: Key::generate(),
            server: Some(stand_in_server(dir, complaint)),
            library_dirs: Vec::new(),
            backend_dir: None,
            offload: AtomicBool::new(true),
            gpu_override: None,
            gpu_choice: Mutex::new(None),
            found: Mutex::new(None),
            weights,
            tier: Tier::Standard,
            model: weights::GEMMA,
            owned: true,
            child: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            working: Arc::new(AtomicUsize::new(0)),
            warned_about_stray: AtomicBool::new(false),
            output: Output::default(),
        }
    }

    /// A stand-in that writes down where it was started and with what, then
    /// dies the way a server whose GPU driver fell over does.
    #[cfg(unix)]
    fn recording_server(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let calls = dir.join("calls");
        let script = format!(
            "#!/bin/sh\necho \"$(pwd) $*\" >> '{}'\necho 'ggml_vulkan: device lost' >&2\nexit 1\n",
            calls.display()
        );

        let path = dir.join("llama-server");
        std::fs::write(&path, script).expect("should write the stand-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("should make the stand-in executable");
        path
    }

    /// What the recording stand-in was asked to do, one line per start.
    #[cfg(unix)]
    fn calls(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    #[cfg(unix)]
    fn recording_engine(dir: &Path, offload: bool, backend_dir: Option<PathBuf>) -> Engine {
        let mut engine = engine_that_dies_at_once(dir, None);
        engine.server = Some(recording_server(dir));
        engine.offload = AtomicBool::new(offload);
        // Whatever this platform defaults to, these tests are about the GPU.
        engine.gpu_override = Some(true);
        engine.backend_dir = backend_dir;
        engine
    }

    /// A GPU that kills the engine on the way up costs one restart, not the
    /// engine: the machine ran Chief on its CPU before there was a GPU build,
    /// and it has to go on doing so.
    #[cfg(unix)]
    #[tokio::test]
    async fn starts_again_on_the_cpu_when_a_gpu_start_dies() {
        let dir = scratch("gpu-fallback");
        let engine = recording_engine(&dir, true, None);
        let client = engine.client().expect("loopback is allowed");

        let error = engine
            .start_and_wait(&client)
            .await
            .expect_err("the stand-in dies on the CPU as well");

        let calls = calls(&dir);
        assert_eq!(calls.len(), 2, "one GPU start, one CPU start: {calls:?}");
        assert!(
            !calls[0].contains("--device none"),
            "the first start should be allowed the GPU: {calls:?}"
        );
        assert!(
            calls[1].ends_with("--device none"),
            "the second start should keep off it: {calls:?}"
        );
        assert!(
            error.to_string().contains("device lost"),
            "the last start's own words are still the report: {error}"
        );

        // And it stays off: the GPU is not given another go on the next start.
        assert!(!engine.offload.load(Ordering::SeqCst));

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }

    /// Any page in a browser can reach the engine's port, so it is started with
    /// a key. Every account on the machine can read a command line, so the key
    /// must not be on it.
    #[cfg(unix)]
    #[tokio::test]
    async fn locks_the_server_without_showing_the_key_to_the_whole_machine() {
        use std::os::unix::fs::PermissionsExt;

        let dir = scratch("locked");
        let mut engine = recording_engine(&dir, false, None);
        let server = dir.join("llama-server");
        std::fs::write(
            &server,
            format!(
                "#!/bin/sh\necho \"$LLAMA_API_KEY\" > '{0}/key'\necho \"$*\" > '{0}/arguments'\nexit 1\n",
                dir.display()
            ),
        )
        .expect("should write the stand-in");
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755))
            .expect("should make the stand-in executable");
        engine.server = Some(server);

        let client = engine.client().expect("loopback is allowed");
        let _ = engine.start_and_wait(&client).await;

        let given = std::fs::read_to_string(dir.join("key")).expect("should have been started");
        let arguments = std::fs::read_to_string(dir.join("arguments")).expect("and with arguments");
        assert_eq!(given.trim(), engine.key().expose());
        assert!(arguments.contains("--host 127.0.0.1"), "{arguments}");
        assert!(!arguments.contains(engine.key().expose()));

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }

    #[tokio::test]
    async fn sends_the_key_to_its_own_server_and_to_nobody_elses() {
        for owned in [true, false] {
            let (host, server) = llama::test_support::serve(vec![(
                "HTTP/1.1 200 OK",
                r#"{"choices":[{"message":{"role":"assistant","content":"Yes."}}]}"#,
            )]);
            let mut engine = Engine::stopped();
            engine.base_url = host;
            engine.owned = owned;

            engine
                .client()
                .expect("loopback is allowed")
                .chat(&llama::ChatRequest::new("chief", Vec::new()))
                .await
                .expect("the stub should answer");

            let sent = server.await.expect("the stub should finish").remove(0);
            let expected = format!("Bearer {}", engine.key().expose());
            assert_eq!(sent.contains(&expected), owned, "{sent}");
        }
    }

    /// The retry exists for the GPU. An engine already on the CPU that dies is
    /// reported at once rather than started a second time the same way.
    #[cfg(unix)]
    #[tokio::test]
    async fn does_not_retry_an_engine_that_was_on_the_cpu_already() {
        let dir = scratch("no-second-cpu-start");
        let engine = recording_engine(&dir, false, None);
        let client = engine.client().expect("loopback is allowed");

        engine
            .start_and_wait(&client)
            .await
            .expect_err("the stand-in always dies");

        let calls = calls(&dir);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].ends_with("--device none"), "{calls:?}");

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }

    /// The Linux bug this guards: installed, the server is in `usr/bin` and
    /// its backends in `usr/lib/Chief`, and started anywhere else it finds
    /// none and stops with `no backends are loaded`.
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_the_server_in_the_directory_that_holds_its_backends() {
        let dir = scratch("runs-in-backend-dir");
        let backends = dir.join("lib");
        std::fs::create_dir_all(&backends).expect("should create the directory");
        let engine = recording_engine(&dir, false, Some(backends.clone()));
        let client = engine.client().expect("loopback is allowed");

        engine
            .start_and_wait(&client)
            .await
            .expect_err("the stand-in always dies");

        let calls = calls(&dir);
        let started_in = calls[0].split(' ').next().map(PathBuf::from);
        assert_eq!(
            started_in.map(|path| path.canonicalize().expect("should resolve")),
            Some(backends.canonicalize().expect("should resolve")),
            "{calls:?}"
        );

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }

    /// The report this test exists for: on macOS 12 the bundled build is dead
    /// at dynamic-link time, and Chief told the user their model might not fit
    /// in this machine's memory — so they downloaded a smaller one, which of
    /// course changed nothing. The engine had said exactly what was wrong on a
    /// stream nobody was reading.
    ///
    /// Unix only: the stand-in is a shell script, and there is no portable way
    /// to conjure an executable that writes to stderr without building one.
    #[cfg(unix)]
    #[tokio::test]
    async fn reports_what_the_engine_said_rather_than_guessing_why_it_stopped() {
        const COMPLAINT: &str = "dyld: Symbol not found: (_cblas_sgemm$NEWLAPACK$ILP64)";

        let dir = scratch("last-words");
        let engine = engine_that_dies_at_once(&dir, Some(COMPLAINT));
        let client = engine.client().expect("loopback is allowed");

        let error = engine
            .start_and_wait(&client)
            .await
            .expect_err("a server that exits at once cannot answer");
        let reported = error.to_string();

        assert!(
            reported.contains(COMPLAINT),
            "the engine's own words are the diagnosis and should be passed on: {reported}"
        );
        assert!(
            !reported.contains("memory"),
            "nothing observed here says anything about memory, so nothing should claim it: {reported}"
        );

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }

    /// And the other half. An exit on its own establishes nothing, so when
    /// there is nothing to quote the message has to say so rather than fill
    /// the gap with the likeliest-sounding cause.
    #[cfg(unix)]
    #[tokio::test]
    async fn admits_it_does_not_know_when_the_engine_dies_without_a_word() {
        let dir = scratch("silence");
        let engine = engine_that_dies_at_once(&dir, None);
        let client = engine.client().expect("loopback is allowed");

        let error = engine
            .start_and_wait(&client)
            .await
            .expect_err("a server that exits at once cannot answer");
        let reported = error.to_string();

        assert!(
            reported.contains("stopped before it could answer"),
            "the exit is the one thing known, and should be said: {reported}"
        );
        assert!(
            reported.contains("wrote nothing"),
            "having nothing to go on is itself the finding: {reported}"
        );

        std::fs::remove_dir_all(&dir).expect("should clean up");
    }
}
