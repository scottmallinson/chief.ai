//! The model file the engine loads.
//!
//! llama.cpp runs a single GGUF file off disk, so Chief owns one: it knows
//! where the file belongs, whether it is there, and how to fetch it the first
//! time with a progress bar rather than a terminal.
//!
//! ## The one thing here that leaves the machine
//!
//! Downloading the weights is the only outbound request in this module, and it
//! is the narrowest one that can exist: a fixed URL on [`SOURCE_HOST`], sent
//! with no token, no cookie and no body. Nothing about the user — not their
//! work, not their questions, not their identity — is part of it, and it
//! happens once, when they press the button. Every hop is required to be
//! HTTPS, and a redirect that tries to leave HTTPS fails the download.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::probe::Tier;

/// One model Chief can run, and everything needed to fetch and name it.
///
/// A catalogue rather than a single pinned file, because the machine decides.
/// Every entry here must be a model llama.cpp recognises for **native tool
/// calling**: Chief's orchestrator asks the model which tool to run and with
/// what arguments through the model's own chat template, so a template with no
/// tool-use structures is not a smaller option, it is a different application.
/// That is why Gemma 3 and Phi-4-mini were measured and rejected: neither made
/// a single tool call in Chief's setup, however small they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// What a person calls it.
    pub name: &'static str,
    /// The quantisation, which is what makes it fit. Q4_K_M is the usual
    /// balance between size and quality.
    pub quantisation: &'static str,
    /// The file on disk. Named after the release it came from, so a future
    /// upgrade lands beside it rather than silently replacing it.
    pub file_name: &'static str,
    /// Where the weights come from. Pinned to a revision rather than a branch,
    /// so the file Chief downloads today is the file it downloaded yesterday.
    pub source: &'static str,
    /// The SHA-256 of that file, as the host publishes it. What arrives has to
    /// be this exact file: the one Chief was measured with, all of it, and
    /// nothing anybody put in its place.
    pub sha256: &'static str,
    /// Roughly what it holds once loaded, in mebibytes: the weights plus a
    /// working KV cache. Shown to the user before a download starts, because
    /// "2 GB" is the number they need and "Q4_K_M" is not.
    ///
    /// A rounded figure for a screen, not the arithmetic. What it actually
    /// costs at a given context window is [`resident_mb`], and a test keeps
    /// the two from drifting apart.
    pub approx_resident_mb: u32,
    /// The weights alone, in mebibytes. The fixed half of what the engine
    /// holds; the other half is the KV cache, which the context window buys.
    pub weights_mb: u32,
    /// Transformer blocks. One KV cache entry per layer per token.
    pub layers: u32,
    /// Key/value heads — grouped-query attention, so fewer than the attention
    /// heads, and it is this number the cache is sized by.
    pub kv_heads: u32,
    /// Width of one head.
    pub head_dim: u32,
}

/// Bytes per KV element at the engine's default precision.
///
/// **This is the lever the DLE specification asked for and could not have.**
/// It wanted runtime allocations capped at 4 GB; llama.cpp has no allocation
/// cap, because resident memory is not capped, it is *chosen* — by the tier
/// (which model), by `--ctx-size` (how many tokens of cache), and by this. The
/// engine keeps K and V at f16; `--cache-type-k q8_0 --cache-type-v q8_0`
/// roughly halves the KV term for a quality cost that has not been measured
/// here, which is why Chief does not pass it yet and why the arithmetic below
/// takes the precision as an argument rather than assuming it.
pub const KV_BYTES_F16: u32 = 2;

/// The same, at `q8_0`.
pub const KV_BYTES_Q8: u32 = 1;

/// What one token of context costs in KV cache, in bytes.
///
/// `layers × kv_heads × head_dim × 2` — the two being K and V — times the
/// precision. For Llama 3.2 3B at f16 that is 28 × 8 × 128 × 2 × 2 =
/// **114,688 bytes, or 112 KiB a token**, which is the figure the plan quotes.
#[must_use]
pub const fn kv_bytes_per_token(model: Model, kv_bytes: u32) -> u64 {
    (model.layers as u64)
        * (model.kv_heads as u64)
        * (model.head_dim as u64)
        * 2
        * (kv_bytes as u64)
}

/// Roughly what the engine holds resident: the weights, plus a full KV cache
/// at this context window.
///
/// Derived rather than remembered, so "does this fit" is arithmetic somebody
/// can check rather than a number somebody once wrote down. At ctx 8192 the
/// standard model's cache is 8192 × 112 KiB = **896 MiB**, on top of ~2,000 MiB
/// of weights — about 2.9 GB, which fits under the 4 GB the specification asked
/// for, with less headroom than it implied.
#[must_use]
pub const fn resident_mb(model: Model, context_size: u32, kv_bytes: u32) -> u32 {
    let cache = kv_bytes_per_token(model, kv_bytes) * (context_size as u64);
    let cache_mb = cache / (1024 * 1024);

    model.weights_mb + (cache_mb as u32)
}

/// The model both tiers run: Gemma 4 E2B.
///
/// **Chosen by measurement, across eight models.** On the Intel Mac mini with
/// 8 GB, five repeats each, in the default configuration and with the router
/// on, it had the highest score (95.4 to 96.6 over four runs after the
/// scorer's false alarms were fixed), a valid tool call 100% of the time on
/// four of the five runs it was measured in, and no invented content on a day
/// with nothing in it. It peaked at 2.8 to 3.1 GB resident against a 5,080 MB
/// budget, and 0 of 480 runs swapped from a clean start. The 3B Llama it
/// replaces sent a valid tool call 74% of the time without the router, and
/// Qwen3 1.7B gets the end time of a one-to-one wrong on every run of the
/// "tomorrow" question. Details in the pull request that changed this.
///
/// The geometry is read from the GGUF: 15 layers hold a cache (the rest share
/// it), one KV head, a head width of 512. The cache is therefore small, and the
/// weights are what the download costs.
pub const GEMMA: Model = Model {
    name: "Gemma 4 E2B Instruct",
    quantisation: "Q4_K_M",
    file_name: "google_gemma-4-E2B-it-Q4_K_M.gguf",
    source: "https://huggingface.co/bartowski/google_gemma-4-E2B-it-GGUF/resolve/81012ba3538e061d5ee003f11f25335b17f82e2d/google_gemma-4-E2B-it-Q4_K_M.gguf",
    sha256: "923c4c86177d2ee173a7f5b4fa3d0ac65f5962ab15e6d6a5bc250aec4fd7bf7e",
    approx_resident_mb: 3600,
    weights_mb: 3302,
    layers: 15,
    kv_heads: 1,
    head_dim: 512,
};

/// The small model that places a question by meaning: EmbeddingGemma 2, Q8_0.
///
/// Fetched from the same host under the same rules as the main weights, and
/// held to the same invariants by the same tests. It is optional: a machine
/// where it is missing or will not start runs the tool loop exactly as before.
pub const EMBEDDER: Model = Model {
    name: "EmbeddingGemma 2",
    quantisation: "Q8_0",
    file_name: "embeddinggemma-2-Q8_0.gguf",
    source: "https://huggingface.co/ggml-org/embeddinggemma-2-GGUF/resolve/58faf90940886df2d62be555c8765d00dac362c5/embeddinggemma-2-Q8_0.gguf",
    sha256: "2188ac1deca4b77dffefd603c2776a9d76d9d74ec01841392982ebb840b09135",
    approx_resident_mb: 320,
    weights_mb: 296,
    // An embedding model keeps no cache between requests, so there is no
    // per-token cost to size.
    layers: 0,
    kv_heads: 0,
    head_dim: 0,
};

/// Everything Chief downloads.
///
/// Test-only: production reaches a model through [`for_tier`] or [`EMBEDDER`],
/// and this exists so the invariants every entry must hold — a pinned HTTPS
/// source on the model host, a file name nothing else shares — are asserted
/// across the whole catalogue rather than against whichever one someone
/// remembered.
#[cfg(test)]
const CATALOGUE: [Model; 2] = [GEMMA, EMBEDDER];

/// The model this machine gets.
///
/// Both tiers run the same model. The tier still decides the context window,
/// which is what differs in what the machine holds.
#[must_use]
pub const fn for_tier(_tier: Tier) -> Model {
    GEMMA
}

/// The only host these weights are ever fetched from.
const SOURCE_HOST: &str = "huggingface.co";

/// The folder inside the app's data directory that holds models.
const FOLDER: &str = "models";

/// How the download is going, as the setup screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    /// What is happening, phrased for the person reading it.
    pub status: String,
    /// Bytes fetched so far.
    #[serde(default)]
    pub completed: u64,
    /// Bytes in the whole file, when the server says.
    #[serde(default)]
    pub total: u64,
}

/// What can go wrong getting the weights onto this machine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("refusing to download the model from '{0}' — only {SOURCE_HOST} over HTTPS")]
    UntrustedSource(String),
    #[error("could not reach {SOURCE_HOST} to download the model: {0}")]
    Transport(String),
    #[error("downloading the model failed with HTTP {status}")]
    Status { status: u16 },
    #[error("could not write the model to {path}: {source}")]
    Storage {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "what arrived is not the model Chief asked for, so it was deleted. Try the download again."
    )]
    NotAModel,
}

impl serde::Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// A short, human name for the model, for the setup screen and settings.
impl Model {
    /// How the model is named to a person: "Llama 3.2 3B Instruct (Q4_K_M)".
    #[must_use]
    pub fn describe(&self) -> String {
        format!("{} ({})", self.name, self.quantisation)
    }

    /// Where this model belongs inside the app's data directory.
    ///
    /// Keyed on the file name, so switching tiers lands the new weights beside
    /// the old ones rather than on top of them.
    #[must_use]
    pub fn path(&self, data_dir: &Path) -> PathBuf {
        data_dir.join(FOLDER).join(self.file_name)
    }
}

/// Where a download in progress is written. Kept beside the finished file so
/// the rename that completes it never crosses a filesystem boundary.
fn part_path(destination: &Path) -> PathBuf {
    destination.with_extension("gguf.part")
}

/// Only ever talk HTTPS, however many hops the host redirects us through.
///
/// Hugging Face serves the file itself from a CDN, so redirects have to be
/// followed — but a redirect down to plain HTTP would put the transfer on the
/// network in the clear, and is refused.
fn https_only() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.url().scheme() != "https" {
            return attempt.error(std::io::Error::other("a redirect tried to leave HTTPS"));
        }

        if attempt.previous().len() >= 10 {
            return attempt.error(std::io::Error::other("too many redirects"));
        }

        attempt.follow()
    })
}

/// Download the weights to `destination`, reporting progress as it goes.
///
/// A part-finished download is resumed rather than restarted: this is a couple
/// of gigabytes, and a dropped connection three quarters of the way through
/// should not cost the whole thing.
pub async fn download<F>(model: &Model, destination: &Path, mut on_progress: F) -> Result<(), Error>
where
    F: FnMut(DownloadProgress),
{
    let url = reqwest::Url::parse(model.source)
        .map_err(|_| Error::UntrustedSource(model.source.to_string()))?;

    if url.scheme() != "https" || url.host_str() != Some(SOURCE_HOST) {
        return Err(Error::UntrustedSource(url.to_string()));
    }

    let http = reqwest::Client::builder()
        .redirect(https_only())
        // Between one piece and the next, not for the whole file: a slow line is
        // allowed to be slow, and a dead one has to say so rather than leave the
        // bar where it stopped for ever.
        .read_timeout(STALLED)
        .build()
        .map_err(|error| Error::Transport(error.to_string()))?;

    fetch(&http, url, model.sha256, destination, &mut on_progress).await
}

/// How long a download may go without a byte arriving.
const STALLED: std::time::Duration = std::time::Duration::from_secs(60);

/// The transfer itself, once the address has been checked.
async fn fetch<F>(
    http: &reqwest::Client,
    url: reqwest::Url,
    sha256: &str,
    destination: &Path,
    on_progress: &mut F,
) -> Result<(), Error>
where
    F: FnMut(DownloadProgress),
{
    if let Some(folder) = destination.parent() {
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|source| storage(folder, source))?;
    }

    let partial = part_path(destination);
    let already = tokio::fs::metadata(&partial)
        .await
        .map(|file| file.len())
        .unwrap_or(0);

    on_progress(DownloadProgress {
        status: "Contacting the model host".to_string(),
        completed: already,
        total: 0,
    });

    let mut request = http.get(url);
    if already > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={already}-"));
    }

    let response = request
        .send()
        .await
        .map_err(|error| Error::Transport(error.to_string()))?;

    let status = response.status();

    // Everything arrived last time and the last step did not happen: the app
    // was closed, or Windows held the file while something scanned it. There is
    // nothing past the end to send, so asking for it is refused, and it would be
    // refused again on every retry for as long as the file was there.
    if already > 0 && status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        return keep(&partial, sha256, destination, already, already, on_progress).await;
    }

    if !status.is_success() {
        return Err(Error::Status {
            status: status.as_u16(),
        });
    }

    // The host is free to ignore a range request. When it does, what arrives is
    // the whole file from byte zero, so start the part file over rather than
    // appending a second copy onto the first.
    let resuming = already > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut completed = if resuming { already } else { 0 };
    let total = response.content_length().unwrap_or(0) + completed;

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resuming)
        .truncate(!resuming)
        .open(&partial)
        .await
        .map_err(|source| storage(&partial, source))?;

    let mut stream = response.bytes_stream();
    let mut since_report = 0_u64;

    {
        use futures_util::StreamExt;

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| Error::Transport(error.to_string()))?;

            file.write_all(&chunk)
                .await
                .map_err(|source| storage(&partial, source))?;

            completed += chunk.len() as u64;
            since_report += chunk.len() as u64;

            // A progress event per network chunk would be thousands a second
            // for no more information than one every few megabytes.
            if since_report >= REPORT_EVERY {
                since_report = 0;
                on_progress(DownloadProgress {
                    status: "Downloading the model".to_string(),
                    completed,
                    total,
                });
            }
        }
    }

    file.flush()
        .await
        .map_err(|source| storage(&partial, source))?;
    drop(file);

    keep(&partial, sha256, destination, completed, total, on_progress).await
}

/// Check that a whole file is the one asked for and put it where the engine
/// looks.
///
/// The file is read back rather than checked as it arrives, so a download that
/// was resumed, or one that only needed this step, is checked the same way and
/// what is checked is what reached the disk.
async fn keep<F>(
    partial: &Path,
    sha256: &str,
    destination: &Path,
    completed: u64,
    total: u64,
    on_progress: &mut F,
) -> Result<(), Error>
where
    F: FnMut(DownloadProgress),
{
    on_progress(DownloadProgress {
        status: "Checking the download".to_string(),
        completed,
        total,
    });

    if fingerprint(partial).await? != sha256 {
        // Keeping it would poison the resume: the next attempt would append to
        // whatever this is instead of fetching the model.
        let _ = tokio::fs::remove_file(partial).await;

        return Err(Error::NotAModel);
    }

    tokio::fs::rename(partial, destination)
        .await
        .map_err(|source| storage(destination, source))?;

    on_progress(DownloadProgress {
        status: "Done".to_string(),
        completed,
        total,
    });

    Ok(())
}

/// How much has to arrive before the screen is told about it again.
const REPORT_EVERY: u64 = 4 * 1024 * 1024;

/// The SHA-256 of a file, in the lower-case hex the model host uses.
async fn fingerprint(path: &Path) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let file = path.to_path_buf();
    // Seconds of work on a few gigabytes, so not on a thread the window needs.
    let read = tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(file)?;
        let mut hasher = Sha256::new();
        let mut piece = vec![0_u8; 1024 * 1024];

        loop {
            match file.read(&mut piece)? {
                0 => break,
                read => hasher.update(&piece[..read]),
            }
        }

        Ok(hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    })
    .await
    .unwrap_or_else(|stopped| Err(std::io::Error::other(stopped)));

    read.map_err(|source| storage(path, source))
}

fn storage(path: &Path, source: std::io::Error) -> Error {
    Error::Storage {
        path: path.display().to_string(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_a_pinned_https_url_on_the_model_host() {
        for model in CATALOGUE {
            let url = reqwest::Url::parse(model.source).expect("should be a URL");

            assert_eq!(url.scheme(), "https", "{}", model.name);
            assert_eq!(url.host_str(), Some(SOURCE_HOST), "{}", model.name);
            assert!(
                url.path().ends_with(model.file_name),
                "the URL and the file name should agree for {}: {url}",
                model.name
            );

            // Pinned to a revision, not a branch. `/resolve/main/` would let
            // the file change underneath an installation that already has it.
            assert!(
                !url.path().contains("/resolve/main/"),
                "{} is pinned to a branch rather than a revision",
                model.name
            );
        }
    }

    /// The figure the cache is sized by, derived rather than remembered.
    ///
    /// Gemma 4 E2B is 15 layers × 1 KV head × 512 head dim, K and V, at two
    /// bytes each: 30,720 bytes, or 30 KiB a token.
    ///
    /// Proved by dropping the factor of two — sizing the cache for K and
    /// forgetting V, which is the mistake this arithmetic is most likely to
    /// make and the one that would understate the window by half:
    ///
    /// ```text
    ///   left: 57344
    ///  right: 114688
    /// ```
    #[test]
    fn one_token_of_context_costs_what_the_geometry_says() {
        assert_eq!(kv_bytes_per_token(GEMMA, KV_BYTES_F16), 30_720);
        assert_eq!(kv_bytes_per_token(GEMMA, KV_BYTES_F16) / 1024, 30);
    }

    /// **Resident memory is chosen, not capped.** The DLE specification asked
    /// for allocations to be held under 4 GB; llama.cpp has no allocation cap,
    /// so what there is instead is this arithmetic and the three levers that
    /// move it — the tier, the context window, and KV precision.
    ///
    /// At the standard tier's 8192 the cache is 240 MiB on top of 3,302 MiB of
    /// weights: about 3.5 GB. The benchmark measured 2.8 to 3.1 GB resident on
    /// the 8 GB test machine, because the figure here is an upper bound that
    /// counts every layer's cache at the full window.
    #[test]
    fn the_standard_tier_holds_about_three_and_a_half_gigabytes() {
        assert_eq!(resident_mb(GEMMA, 8192, KV_BYTES_F16), 3_542);
    }

    /// The lever Chief does not pull yet, reported so it is visible before it
    /// is needed. `--cache-type-k/v q8_0` halves the KV term.
    #[test]
    fn quantising_the_cache_halves_what_the_window_costs() {
        let f16 = resident_mb(GEMMA, 8192, KV_BYTES_F16) - GEMMA.weights_mb;
        let q8 = resident_mb(GEMMA, 8192, KV_BYTES_Q8) - GEMMA.weights_mb;

        assert_eq!(f16, 240);
        assert_eq!(q8, f16 / 2);
    }

    /// The rounded figure on the setup screen and the arithmetic behind it are
    /// two numbers about the same thing, so they are kept within sight of each
    /// other rather than left to drift.
    #[test]
    fn the_number_shown_before_a_download_agrees_with_the_arithmetic() {
        for (model, context_size) in [(GEMMA, 8192), (GEMMA, 4096)] {
            let derived = resident_mb(model, context_size, KV_BYTES_F16);
            let shown = model.approx_resident_mb;

            let gap = derived.abs_diff(shown);

            assert!(
                gap * 4 <= derived,
                "{} is shown as {shown} MiB and works out at {derived} MiB",
                model.name
            );
        }
    }

    #[test]
    fn no_two_models_share_a_file_name() {
        // They land in one folder, so a shared name would have the light tier
        // load the standard model's weights, or the reverse.
        for (at, model) in CATALOGUE.iter().enumerate() {
            for other in &CATALOGUE[at + 1..] {
                assert_ne!(model.file_name, other.file_name);
            }
        }
    }

    #[test]
    fn both_tiers_run_the_model_the_benchmark_chose() {
        assert_eq!(for_tier(Tier::Standard), GEMMA);
        assert_eq!(for_tier(Tier::Light), GEMMA);
    }

    #[test]
    fn the_weights_live_under_the_apps_own_data_directory() {
        let data_dir = Path::new("/home/someone/.local/share/chief");

        assert_eq!(
            GEMMA.path(data_dir),
            Path::new("/home/someone/.local/share/chief/models").join(GEMMA.file_name)
        );
    }

    #[test]
    fn a_download_in_progress_sits_beside_the_finished_file() {
        let destination = GEMMA.path(Path::new("/data"));
        let partial = part_path(&destination);

        assert_eq!(partial.parent(), destination.parent());
        assert!(partial.to_string_lossy().ends_with(".part"));
    }

    /// What `fetch` does with a host that sends `body`, given what an earlier
    /// attempt left behind: the outcome, the finished file, and the part file.
    async fn fetched(
        name: &str,
        left_over: Option<&[u8]>,
        response: (&'static str, String),
        sha256: &str,
    ) -> (Result<(), Error>, Option<Vec<u8>>, bool) {
        let root = std::env::temp_dir().join(format!("chief-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("a scratch folder");
        let destination = root.join("model.gguf");
        let partial = part_path(&destination);
        if let Some(bytes) = left_over {
            std::fs::write(&partial, bytes).expect("a part file");
        }

        let (host, _server) = crate::llama::test_support::serve(vec![response]);
        let outcome = fetch(
            &reqwest::Client::new(),
            reqwest::Url::parse(&host).expect("a URL"),
            sha256,
            &destination,
            &mut |_| {},
        )
        .await;

        let kept = std::fs::read(&destination).ok();
        let part_left = partial.exists();
        let _ = std::fs::remove_dir_all(&root);

        (outcome, kept, part_left)
    }

    /// `sha256sum` of "GGUF and the rest".
    const WHOLE: &str = "166f1a315a7c541a4ee98b4912d6e43b2e277110a730ffb1c7513b2eed1fed96";

    #[tokio::test]
    async fn keeps_the_file_it_asked_for() {
        let sent = ("HTTP/1.1 200 OK", "GGUF and the rest".to_string());
        let (outcome, kept, part_left) = fetched("whole", None, sent, WHOLE).await;

        outcome.expect("this is the file");
        assert_eq!(kept.as_deref(), Some(&b"GGUF and the rest"[..]));
        assert!(!part_left);
    }

    /// Looking like a model is not enough. A file swapped at the host, or on
    /// the way, or damaged on the disk, starts with the right four bytes too.
    #[tokio::test]
    async fn refuses_a_model_that_is_not_the_one_it_asked_for() {
        let swapped = ("HTTP/1.1 200 OK", "GGUF and something else".to_string());
        let (outcome, kept, part_left) = fetched("swapped", None, swapped, WHOLE).await;

        assert!(matches!(outcome, Err(Error::NotAModel)), "{outcome:?}");
        assert_eq!(kept, None, "the engine must never be given it");
        assert!(!part_left, "the next attempt would add to it");
    }

    /// The bytes that arrived now can be right and the ones from last time not.
    #[tokio::test]
    async fn checks_what_an_earlier_attempt_left_as_well_as_what_arrived() {
        let rest = || ("HTTP/1.1 206 Partial Content", " the rest".to_string());

        let (outcome, kept, _) = fetched("resumed", Some(b"GGUF and"), rest(), WHOLE).await;
        outcome.expect("the two halves make the file");
        assert_eq!(kept.as_deref(), Some(&b"GGUF and the rest"[..]));

        let (outcome, kept, _) = fetched("damaged", Some(b"GGUF xxx"), rest(), WHOLE).await;
        assert!(matches!(outcome, Err(Error::NotAModel)), "{outcome:?}");
        assert_eq!(kept, None);
    }

    #[test]
    fn every_model_carries_a_whole_fingerprint() {
        for model in CATALOGUE {
            assert!(
                model.sha256.len() == 64
                    && model
                        .sha256
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
                "{} could never be matched",
                model.name
            );
        }
    }

    #[test]
    fn reports_progress_the_way_the_setup_screen_reads_it() {
        let progress = DownloadProgress {
            status: "Downloading the model".to_string(),
            completed: 40,
            total: 100,
        };

        let body = serde_json::to_value(&progress).expect("should serialize");

        assert_eq!(body["status"], serde_json::json!("Downloading the model"));
        assert_eq!(body["completed"], serde_json::json!(40));
        assert_eq!(body["total"], serde_json::json!(100));
    }

    #[test]
    fn describes_the_model_for_the_setup_screen() {
        assert_eq!(GEMMA.describe(), "Gemma 4 E2B Instruct (Q4_K_M)");
        assert_eq!(EMBEDDER.describe(), "EmbeddingGemma 2 (Q8_0)");
    }

    /// The real download, against the real host.
    ///
    /// Everything else here is offline, because the one outbound request in
    /// this app should not be something a routine `cargo test` makes. But the
    /// pinned URL, the HTTPS-only redirect policy and the resume path are all
    /// promises about a host nobody here controls, and a stub server cannot
    /// keep them: Hugging Face answers `/resolve/` with a redirect to a CDN
    /// that may or may not honour a `Range` header. So this test exists, and
    /// is run deliberately:
    ///
    /// ```text
    /// cargo test --manifest-path src-tauri/Cargo.toml \
    ///   weights::tests::downloads_the_real_weights -- --ignored --nocapture
    /// ```
    ///
    /// It seeds a part file first, so the request it makes is the resume one —
    /// the harder of the two paths, and the one a dropped connection uses.
    #[tokio::test]
    #[ignore = "downloads two gigabytes from huggingface.co"]
    async fn downloads_the_real_weights_and_resumes_a_partial_one() {
        let dir = std::env::temp_dir().join(format!("chief-weights-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir)
            .await
            .expect("should create");

        // The ignored test exercises the real host, so it uses the model a
        // standard machine would actually fetch.
        let model = GEMMA;
        let destination = model.path(&dir);
        let partial = part_path(&destination);
        tokio::fs::create_dir_all(destination.parent().expect("has a parent"))
            .await
            .expect("should create");

        // A download that got 8 MiB in and then dropped.
        const SEEDED: u64 = 8 * 1024 * 1024;
        let head = reqwest::Client::new()
            .get(model.source)
            .header(reqwest::header::RANGE, format!("bytes=0-{}", SEEDED - 1))
            .send()
            .await
            .expect("should reach the model host")
            .bytes()
            .await
            .expect("should read the first megabytes");

        assert_eq!(head.len() as u64, SEEDED, "the host should honour a range");
        tokio::fs::write(&partial, &head)
            .await
            .expect("should write");

        let mut last = None;
        download(&model, &destination, |progress| last = Some(progress))
            .await
            .expect("should download the weights");

        let finished = last.expect("should have reported progress");
        assert_eq!(finished.status, "Done");
        assert_eq!(
            finished.completed, finished.total,
            "a finished download should have reported the whole file"
        );

        let written = tokio::fs::metadata(&destination)
            .await
            .expect("should be on disk")
            .len();

        assert_eq!(
            written, finished.total,
            "the file should be the size reported"
        );
        assert!(
            written > SEEDED,
            "the resumed download should have added to the part file"
        );
        assert!(
            !partial.exists(),
            "the part file should have been renamed into place"
        );

        tokio::fs::remove_dir_all(&dir)
            .await
            .expect("should clean up");
    }

    /// X2: a part file that is not the model must never be renamed into place.
    ///
    /// This is a failure the fingerprint exists for — a login wall, an error
    /// page or a truncated transfer saved under the model's name, and handed to
    /// the engine, which fails in a much less obvious way. Like the test above
    /// it needs the real host, because the resume is the path being proved; but
    /// it seeds the part file to a kilobyte short of the whole thing, so the
    /// request it makes is a kilobyte rather than a gigabyte:
    ///
    /// ```text
    /// cargo test --manifest-path src-tauri/Cargo.toml \
    ///   weights::tests::a_poisoned_part_file -- --ignored --nocapture
    /// ```
    #[tokio::test]
    #[ignore = "reaches huggingface.co"]
    async fn a_poisoned_part_file_is_rejected_rather_than_handed_to_the_engine() {
        use tokio::io::AsyncWriteExt;

        let dir = std::env::temp_dir().join(format!("chief-poison-{}", std::process::id()));
        let model = EMBEDDER;
        let destination = model.path(&dir);
        let partial = part_path(&destination);
        tokio::fs::create_dir_all(destination.parent().expect("has a parent"))
            .await
            .expect("should create");

        let total = reqwest::Client::new()
            .head(model.source)
            .send()
            .await
            .expect("should reach the model host")
            .content_length()
            .expect("the host should say how big the file is");

        // A download that went almost all the way — but what arrived was a
        // login page, not a model. Sparse beyond the first bytes, so proving
        // this costs a kilobyte of transfer and nothing on disk.
        const LEFT: u64 = 1024;
        let mut seeded = tokio::fs::File::create(&partial)
            .await
            .expect("should create");
        seeded
            .write_all(b"<html><body>Sign in to continue</body></html>")
            .await
            .expect("should write");
        seeded
            .set_len(total - LEFT)
            .await
            .expect("should size the part file");
        seeded.flush().await.expect("should flush");
        drop(seeded);

        let outcome = download(&model, &destination, |_| {}).await;

        assert!(
            matches!(outcome, Err(Error::NotAModel)),
            "a part file that is not a model should be refused, got {outcome:?}"
        );
        assert!(
            !destination.exists(),
            "nothing that failed the check should be renamed into place"
        );
        assert!(
            !partial.exists(),
            "the poisoned part file should be removed, or the next attempt \
             would append to it instead of fetching the model"
        );

        tokio::fs::remove_dir_all(&dir)
            .await
            .expect("should clean up");
    }

    /// A download that finished and was never put in place used to be asked for
    /// from beyond its own end, refused with a 416, and refused again on every
    /// retry until somebody found the `.part` file and deleted it.
    #[tokio::test]
    async fn a_download_that_only_needed_its_last_step_is_finished() {
        let refused = ("HTTP/1.1 416 Range Not Satisfiable", String::new());
        let (outcome, kept, _) =
            fetched("last-step", Some(b"GGUF and the rest"), refused, WHOLE).await;

        outcome.expect("nothing was left to download");
        assert_eq!(kept.as_deref(), Some(&b"GGUF and the rest"[..]));
    }
}
