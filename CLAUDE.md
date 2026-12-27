# CLAUDE.md

Guidance for Claude Code (and any other agent or contributor) working in this repository.

**This repository is public and accepts outside contributions.** If you are contributing rather
than maintaining, [CONTRIBUTING.md](CONTRIBUTING.md) is the shorter door: setup, the checks to run,
how commit types decide whether a change ships, and what review looks for. This file is the long
explanation of _why_ the code looks the way it does, and it is the better read before a substantial
change — but nothing in it is a hurdle you have to clear before opening a pull request.

A handful of sections here are for whoever is maintaining the project, because they describe things
an outside contributor has no access to: the private tracker, the release identity, the plan. Each
one says so. Everything else applies to anybody working in the tree.

## What this is

**Chief** is a privacy-first, on-device AI chief of staff: a desktop app that answers questions
about your work by reading your tools, keeping a local work log, and reasoning with a local LLM.

## The one non-negotiable rule

**Everything runs on the user's machine.** There is no cloud backend, no remote LLM, and no proxy
server. Concretely:

- Inference goes to a llama.cpp server Chief bundles, starts and stops itself, on loopback at
  `http://127.0.0.1:11435`. Never to a hosted model.
- All persistence is a local SQLite database in the OS app-data directory.
- OAuth is PKCE, done from the desktop app itself. There is no server to exchange codes.
- The only outbound traffic permitted is (a) `localhost`, (b) direct calls to a SaaS API the user has
  explicitly connected (e.g. `api.github.com`), made from Rust with that user's token, and (c) the
  one-off download of the model weights from `huggingface.co`, which carries no token, no cookie and
  nothing about the user. That third one lives in `src-tauri/src/weights.rs` and nowhere else.
- Telemetry, crash reporting and analytics are out of scope. Do not add them.

If a change would send user data anywhere else, it is wrong — stop and raise it instead.

## Stack

| Layer    | Choice                                                    |
| -------- | --------------------------------------------------------- |
| Shell    | Tauri v2                                                  |
| Frontend | React 18, TypeScript, Vite, Tailwind CSS v4, shadcn/ui    |
| Backend  | Rust                                                      |
| LLM      | Bundled `llama-server` (llama.cpp), OpenAI chat API       |
| Database | SQLite via `@tauri-apps/plugin-sql`                       |
| Vectors  | `sqlite-vec`, or cosine similarity in Rust for the MVP    |
| Auth     | Local PKCE OAuth via deep link (`chief://oauth/callback`) |

## Commands

```bash
pnpm install              # install (pnpm is the package manager — do not use npm/yarn)
pnpm engine:fetch         # download the bundled llama.cpp server for this machine
pnpm tauri:dev            # run the desktop app with hot reload
pnpm dev                  # run the frontend alone in a browser
pnpm fix                  # format + lint --fix + rustfmt — run this before `check`, not after it
pnpm check                # format:check + lint + typecheck + test — run before every commit
pnpm test:watch           # vitest in watch mode
pnpm test:e2e             # layout tests in a real browser (builds first; not part of `check`)
pnpm changelog            # regenerate website/changelog.html from CHANGELOG.md
pnpm build                # typecheck + build the frontend bundle
pnpm tauri build --no-bundle   # compile the desktop binary without packaging installers
pnpm rust:fmt             # cargo fmt
pnpm rust:lint            # cargo clippy -D warnings
pnpm rust:test            # cargo test
pnpm verify               # everything CI runs, on this machine — before every push
```

### Verifying without CI

`pnpm verify` is one command per CI job, in the same order, quickest first, so a branch can be
taken as far as CI would take it without waiting for a runner. Each job can be run on its own while working on
that part:

| Command                | CI job               | Roughly                    |
| ---------------------- | -------------------- | -------------------------- |
| `pnpm verify:commits`  | Conventional Commits | instant                    |
| `pnpm verify:frontend` | Frontend             | ~1 min                     |
| `pnpm verify:layout`   | Layout               | ~1.5 min                   |
| `pnpm verify:rust`     | Rust                 | ~4 min                     |
| `pnpm verify:app`      | App build            | ~7 min cold, far less warm |

Two things it cannot cover. `verify:app` builds for **this** machine only, so the platforms you are
not sitting at are unverified until CI builds there — the Rust is portable but the
WebKitGTK/WebView2/WKWebView differences are not. And the PR _title_ is linted by CI rather than by
commitlint here; `verify:commits` checks the commit messages the title is usually taken from.

Anything that builds or runs the desktop app needs `llama-server` on disk first, which is why
`tauri:dev`, `tauri:build` and `verify:app` all run `pnpm engine:fetch`. It is idempotent — a rerun
with the pinned build does nothing — and CI runs it as part of setting a job up.

### What CI does with its minutes

This repository is public and every job runs on a GitHub-hosted standard runner, so none of these
minutes are billed — GitHub Actions is free for public repositories on standard runners, whatever
platform they are. Nothing below is an argument about money, and a change that spends a few more
minutes to answer a question properly is the right change.

What runner time still costs is **the wait**. A pull request is not done until its checks are, so
every minute in the slowest job is a minute the author is holding the change; a macOS runner can
queue before it starts; and a release is a chain of jobs between a merge and something a person can
download. So the workflows are still written to do each piece of work once, and to fail fast when
they are going to fail — for the feedback loop rather than for the invoice.

- The setup every job repeats lives in `.github/actions/`, not in each job.
  `setup-node` is corepack, Node with a pnpm store cache, and `pnpm install`; `setup-tauri` is that
  plus the WebKitGTK toolchain on Linux, a Rust toolchain, a cargo cache and the llama.cpp engine.
  A new step that more than one job needs belongs in one of those two.
- **The checks live in one file, and both workflows call it.** `.github/workflows/checks.yml` is
  a `workflow_call` workflow holding Frontend, Layout, Rust and the app build. CI calls it on a
  pull request; Release calls it before it bundles anything. That is what makes "a release depends
  on CI being green" true by construction — a release runs the same jobs against the very commit
  it is about to ship, rather than trusting that some earlier run on some other commit was green.
- **A draft runs nothing.** `ci.yml`'s single job is skipped while the pull request is a draft:
  the checks it calls include two app builds, and nobody reads a red draft. The author runs
  `pnpm verify` instead — the same jobs in the same order, on the machine they are already at, and
  faster than waiting for a runner. Two details make it work rather than
  quietly break things. `ready_for_review` has to be added to the trigger's `types`, because it is
  not one of the defaults and `Checks / Complete` is a required check: without it a pull request
  marked ready would sit forever waiting for a run that never starts. And the guard tests
  `github.event_name` as well as the flag, because `workflow_dispatch` carries no `pull_request`
  object, `null == false` is false, and gating on the flag alone would disable the manual trigger.
- **Cancel superseded runs.** Pushing again to a pull request cancels the run it replaced.
- **Cache anything downloaded twice** — the pnpm store, the cargo registry and target directory,
  and Chromium and WebKit for the layout tests.
- **`main` is not built.** CI runs on pull requests only. A branch has to be up to date with
  `main` before it can merge, so the tree a pull request proves green is the tree the merge
  produces; running the same jobs again on the merge commit would pay twice for an answer already
  given. Nothing at all runs on a push to `main`.
- **Build where nothing else is looking.** The app is built on macOS and Windows because
  `#[cfg(windows)]` code is compiled on Windows and nowhere else — `engine.rs:493` is where the
  last two fixes on `main` went — and those two jobs are most of how long CI takes. Linux is built
  for a different reason: the Rust job compiles the whole crate there but never _links_ the
  binary, so a missing system library or a link error in the shipped profile would otherwise be
  found by a release, after the version had been committed and tagged. It is the cheapest runner
  there is, which makes it the wrong one to save.
- **Chief ships macOS Apple silicon, macOS Intel, Windows x64 and Linux x64.** The Linux bundle is
  one x64 compile packaged three ways by `bundle.targets: all` — `.AppImage`, `.deb` and `.rpm` —
  and it builds on `ubuntu-22.04` rather than `latest` on purpose: an AppImage and a `.deb` link
  against the glibc and the WebKitGTK of the machine that built them, so the newest runner would
  quietly produce something that refuses to start on anything older. Linux is also still where
  every quick job runs — Frontend, Layout, Rust, commitlint — and the `linux-x64` engine is
  fetched there whether or not a bundle is being built, because Tauri's build script wants the
  sidecar on disk even for `cargo test`.
- **A bundle whose name the site does not know is a 404 button.** `website/support.js` builds every
  download link from a version constant and a filename, and makes no request to GitHub to find out
  what a release actually contains — that would hand every visitor's IP address to GitHub on page
  load, which is a poor opening for a page whose headline is that nothing about you is sent
  anywhere. The cost is that a bundler renaming its output breaks every download silently. So each
  `bundle` matrix entry names the files it is expected to produce, and a step checks them against
  what was built while the release is still a draft. A mismatch stops `publish` and leaves the
  draft sitting there with its assets, which is the failure that workflow is already shaped
  around.
- **Don't build it at all when the change can't reach it.** The `changes` job spends a Linux
  minute working out whether a pull request touches `src-tauri/`, `scripts/`, the manifests,
  `.github/actions/` or `checks.yml`, and the app build is skipped when it does not. A change
  under `src/` is proved by the Frontend job's `pnpm build`; it cannot break platform-conditional
  Rust. Deliberately not all of `.github/workflows/`: `App build (macos-latest)` is the longest job
  here, and rebuilding the app on three runners says nothing about a change to `release.yml`, which
  bundles what is already built, or to `ci.yml`, which only decides who calls `checks.yml`. The
  website is the same case from the other side — a change under `website/` reaches no Rust, and
  `Layout` is what proves it, so it never starts an app build.
- **Fail in seconds, not in minutes.** `setup-tauri` checks the engine is on disk under the name
  the target expects, immediately after fetching it. Tauri only notices a missing sidecar part-way
  through its build script, so the first release to reach bundling spent six macOS minutes
  compiling before saying the file was not there. Six minutes to be told a file is missing is six
  minutes of somebody waiting on a release, which is the whole of the objection.
- **The app build only runs where it answers something.** On a pull request it builds `--debug`,
  because the question is whether the platform-conditional code compiles and links, and
  optimisation is not part of that. On Windows it also bundles the NSIS and MSI installers,
  because Chief hooks into both and nothing else compiles those hooks before a release does. A release skips it entirely: the bundle jobs compile every
  platform straight afterwards, in the profile that actually ships.
- **A release follows a merge, and can also be asked for.** `push` to `main`, plus
  `workflow_dispatch` taking a `ref` that defaults to `main`. It was dispatch-only for a while, to
  spend fewer minutes on the bundles — minutes that turn out not to be billed at all, while
  the thing it really cost was `main` sitting on a shipped fix nobody could download because
  releasing was something a person had to remember. `scripts/release.mjs` still decides whether
  there is anything to release, so a merge of `docs` or `chore` commits ends in seconds with
  `releasing=false` and builds nothing. Two merges close together raise two runs; the concurrency
  group serialises them, the first releases both, and the second finds nothing left to do. The
  `version` job checks out `main` rather than the commit that triggered it for exactly that reason,
  and replays its release commit if something lands while the checks run.
- **Compile a dependency once per target.** Release keys its cargo cache on the target rather than
  the runner — `shared-key: tauri-<target>` — so one release restores what the last one built.
  This matters most on macOS, where both bundles are built on one arm64 runner into different
  target directories: a single key had the two jobs overwriting each other with artifacts the
  other could not use. Pull request debug builds keep their own `tauri-dev-<platform>` caches, so
  a branch cannot evict what a release restores from. Both workflows set the same
  `CARGO_TERM_COLOR`, because rust-cache hashes every `CARGO_*` and `RUST*` variable into the key.
  Chief's own crates are never cached, only its dependencies.
- **One dependency pull request a month, not twenty.** Every bump touches a lockfile, which is
  exactly what makes the app build run, so Dependabot groups minor and patch updates per ecosystem
  and runs monthly — twenty pull requests a month is twenty things to read, which is the cost that
  did not go away. Majors stay on their own — a batch that has to be reverted for one breaking
  change takes the rest with it — and security updates ignore the schedule entirely.

Building the desktop app on Linux needs the WebKitGTK toolchain:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf xdg-utils
```

## Layout

```
src/                     React frontend
  components/            Layout, Sidebar, and view components
    ui/                  shadcn/ui primitives (generated — edit sparingly)
    settings/            One file per card on the settings screen, which SettingsView puts in order
    views/               One component per top-level destination
  lib/                   Shared helpers (cn, navigation model)
  styles/globals.css     Tailwind entry point and design tokens
  test/setup.ts          Vitest + Testing Library setup
e2e/                     Layout tests driven through a real browser — the app, and the site
scripts/                 Build-time tooling (the llama.cpp engine, releases, the changelog page)
website/                 The public site: static HTML, deployed by Vercel
  changelog.html         Generated from CHANGELOG.md — do not edit
src-tauri/               Rust backend
  src/lib.rs             Tauri builder — plugins and command registration
  src/main.rs            Desktop entry point
  binaries/              The fetched llama-server and its libraries (gitignored)
  capabilities/          Tauri permission scopes
  tauri.conf.json        Window, bundle and CSP configuration
```

## Data layer

The SQL plugin owns the connection pool for `sqlite:chief.db`, which resolves to a file in the OS
app-config directory. `plugins.sql.preload` in `tauri.conf.json` makes the plugin connect and
migrate at startup, so the pool is ready before the first command runs.

- Migrations live in `src-tauri/src/db.rs` and are **append-only**: once a version has shipped, add
  a new `Migration` rather than editing an existing one, or installed copies drift from the schema.
- `db::pool(&app)` borrows the plugin's pool. Never open a second pool on the same file.
- Query functions take `&SqlitePool` so they can be tested against an in-memory database; the
  `#[tauri::command]` wrappers stay thin. See `src-tauri/src/work_log.rs` for the pattern.
- The renderer is **not** granted the `sql:*` permissions, so it cannot run arbitrary SQL. All
  database access goes through typed commands. If direct queries are ever wanted, add `sql:default`
  to `src-tauri/capabilities/default.json` — deliberately, not by reflex.

## The engine

`src-tauri/src/engine.rs` owns the `llama-server` process. Chief ships llama.cpp rather than asking
the user to install a runtime, which is the whole reason the engine is a module rather than a URL.

- `scripts/fetch-llama-server.mjs` puts a pinned build in `src-tauri/binaries/`:
  `llama-server-<target triple>` for `externalBin`, and its shared libraries in `lib/` for
  `bundle.resources`. The target is this machine's unless `CHIEF_ENGINE_TARGET` names another —
  which the release needs, because both macOS architectures are built on one arm64 runner and the
  Intel bundle has to link an Intel server. Getting this wrong does not degrade anything: Tauri
  stops with `resource path binaries/llama-server-x86_64-apple-darwin doesn't exist`.
- **Chief ships GPU builds, and every one of them still runs with no GPU.** Apple silicon gets
  Metal, which upstream compiles into the macOS arm64 build with its shaders embedded; Windows x64
  and Linux get upstream's **Vulkan** build, which is the CPU build plus one dynamically loaded
  `ggml-vulkan` library. A machine with no Vulkan driver fails to load that one library —
  silently, error dialogs included — and runs on the CPU backend exactly as before; Mesa's
  software rasteriser (llvmpipe) is a CPU pretending to be a GPU, and ggml skips it. Intel Macs
  and Windows on Arm have no GPU build worth shipping and keep the CPU one. **Vulkan rather than
  CUDA** because it reaches NVIDIA, AMD and Intel alike for about fifty megabytes, where CUDA
  reaches NVIDIA only and brings several hundred megabytes of runtime; `CHIEF_ENGINE_BACKEND=cuda`
  fetches it for a local Windows build, and `=cpu` fetches the build Chief shipped before. The
  choice is in `assetsFor`, which is tested.
- **Chief does not choose a layer count.** The engine's own defaults — `-ngl auto` with
  `--fit on` — put every layer on the GPU and trim that to the memory the device has free, which
  is the only setting that is right for a card nobody here has seen, so `device_arguments` adds
  nothing. **If a GPU start dies, the engine is started again with `--device none`** and stays on
  the CPU for the rest of the run: a machine that ran Chief on its CPU before there was a GPU build
  must go on doing so, whatever its driver does. `CHIEF_ENGINE_GPU=off` does the same from the
  start, for a driver that answers wrongly rather than failing, which nothing can detect.
  **On Windows and Linux the model runs on the CPU until the person ticks "Use graphics card" in
  Settings.** 0.14.0 froze a Core Ultra 7 268V laptop (Arc 140V, memory shared with the system) on
  follow-on questions; a Vulkan driver that hangs rather than fails freezes the whole machine, which
  is not a failed start, so nothing falls back, and a trial run of the model is the hang. Nothing
  can promise a driver is stable, so the default is the one that cannot involve it. Apple silicon
  keeps Metal. Precedence: `CHIEF_ENGINE_GPU` (a developer override) over the Settings box
  (`engine.use_gpu`) over the platform default. `gpu.rs` runs `llama-server --list-devices` only
  when Settings opens, to say what the box would switch on; nothing is decided from it. **Choosing
  between a card and integrated graphics by size or name was built and dropped**: the engine's list
  prints no integrated/discrete flag (checked with `--verbose` on the Arc 140V laptop), so it was a
  guess about a flag the driver already holds, and reading that flag needs Vulkan loaded in
  Chief. llama.cpp itself uses an integrated GPU when it is the only one.
- **ggml loads its backends from the server's own directory and the current directory — not the
  loader path.** That includes the CPU backend, which the Windows and Linux builds pick per
  instruction set at run time. So the server is started in the library directory
  (`backend_dir`). Before that existed, an installed Linux build — sidecar in `usr/bin`,
  libraries in `usr/lib/Chief` — stopped with `no backends are loaded` before reading the model,
  which nothing caught because every test and every `tauri dev` runs with the two side by side.
- `pnpm engine:bench` measures what the GPU buys on the machine it runs on: the fetched server,
  started with Chief's flags, once as Chief starts it and once with `--device none`, reading the
  engine's own timings. **Record the prompt length beside any number it prints**, for the reason
  the on-device validation skill gives.
- `Engine::discover` finds that binary next to the app executable (where Tauri puts a sidecar, in
  both a release install and `tauri dev`), then a `llama-server` on `PATH`, then gives up and says
  so through the setup screen.
- `llama-server` finds its libraries by `$ORIGIN`, which works only where the sidecar and the
  resources land in the same directory — Windows, and nowhere else. macOS splits `Contents/MacOS`
  from `Contents/Resources`; a Linux `.deb`, `.rpm` or AppImage puts the sidecar in `usr/bin` and
  its 39 llama.cpp libraries in `usr/lib/Chief`. `library_dirs` therefore sets the platform's
  loader path explicitly, and the installed app is correct on all three. **What that does not
  cover is bundling.** linuxdeploy walks every ELF in the AppDir and refuses to build an AppImage
  whose dependencies it cannot resolve; it has no way to know Chief sets the loader path at spawn
  time, so it stops with `Could not find dependency: libllama-server-impl.so` — after the whole
  crate has been compiled in release. The Linux bundle job therefore exports `LD_LIBRARY_PATH`
  pointing at the fetched libraries, which is what lets linuxdeploy resolve them and deploy them
  itself. The `.deb` and the `.rpm` need none of this; the AppImage is the only one that inspects
  what it is packaging. A debug build also looks in `src-tauri/binaries/lib`, so the source tree
  works before anything has been bundled.
- `ensure_running` is idempotent and never starts a second server: a health check comes first, so a
  `tauri dev` reload or a server the user is running themselves is left alone.
  `CHIEF_LLAMA_BASE_URL` points Chief at somebody else's server, and marks it not-ours to start or
  kill.
- The process is killed on `RunEvent::Exit`. Nothing else would stop it, and a resident model holds
  a couple of gigabytes after the window has gone.
- The server's **stderr is read rather than inherited**, and the last twenty lines are kept. A
  server that dies on the way up is quoted, not guessed at: Chief used to report every early exit as
  the model not fitting in this machine's memory, and on macOS 12 — where the bundled build wants a
  LAPACK symbol that arrived in 13.3 — the real answer was on that stream the whole time, going to a
  terminal nobody installing the app ever sees. Every line read is written straight back out, so
  `tauri dev` still shows the model loading.
- **One slot, and an inactivity timeout rather than a deadline.** `--parallel 1` because Chief
  asks one question at a time: llama.cpp defaults to four slots and hands each request the least
  recently used one, so consecutive questions meet a cache belonging to some other conversation
  and reusing a prompt never pays. And the HTTP client uses `read_timeout`, not `timeout` — the
  latter bounds the whole exchange including the body, which on a streamed answer is a limit on
  how much the model may say rather than on how long it may stall.
- **`--swa-full` is what lets Gemma reuse a prompt.** Without it llama.cpp keeps most layers' memory
  for a short window only and reads every prompt from its first word. It costs about 100 MB. Not
  `--cache-reuse`: the engine ignored that for Gemma, and with the window kept it would also reuse
  text from the middle of an earlier prompt, worked out against different words.
- **`--spec-type ngram-simple` has the engine guess the next few tokens** from where the same words
  last appeared, and check the guess in one step, because most of what Chief asks for repeats the
  lines it was given. A guess of 16 tokens, not the default 48: on the Jira report the default was
  slower than no guessing. Measured on the 8 GB CPU machine only, so Metal and Vulkan are still to
  check.
- Two things llama.cpp makes unnecessary that Ollama needed. The **context window** is a launch flag
  (`--ctx-size`), not a per-request option, so no request can evict the weights and there is no
  keep-alive to negotiate — the server owns one model for its lifetime. And it **warms itself** as
  it starts, so there is no warm-up to schedule.
- **Stop hangs up on the engine, and nothing else.** `stop_answer` ends the model call that is
  running and refuses the next one; it does not drop the whole question, because a read cut off
  half-way through renewing a sign-in would lose the new token. The engine only notices between
  batches, which is what `--batch-size 512` is for: 5 s to give up on a long prompt rather than 18,
  at the same reading speed.
- **The server is locked with a key** (`key.rs`), because loopback keeps out the network and not a
  web page: `llama-server` answers every origin, so any page open in a browser could use the model
  and read the reply. One key per installation rather than per launch, so an engine orphaned by a
  crash is still usable, and it goes in the environment rather than on the command line, which every
  account can read. The router's server has the same lock. A server the user runs themselves is
  neither locked nor sent the key.
- `--jinja` is not optional: tool calling goes through the model's own chat template, which
  llama.cpp only applies in Jinja mode.

## Watching the corpus

`src-tauri/src/watcher.rs` keeps `corpus_files` in step with a folder the user edits themselves.

- Every command that touches the corpus already reindexes, so the index is correct **whenever Chief
  looks**. The watcher closes the gap between somebody saving a file and something else happening to
  trigger a scan. It is an optimisation, not a dependency: a machine where the watch could not be
  established is exactly as correct as one from before it existed.
- **`Debounce` is pure and takes an `Instant`**, so "a burst collapses into one reindex" is tested
  without sleeping through it. Saving one file produces several events — a write, a rename from a
  temporary file, an attribute change — and reindexing on each is a folder walk apiece.
- **A self-triggered loop is impossible, and needs no mechanism to prevent it.** The plan warned
  that Chief writes here too and a watcher might react to itself. A loop needs an edge from
  reindexing back to the filesystem; reindexing writes only to SQLite, and
  `reindexing_does_not_touch_the_corpus_at_all` asserts the folder is byte-identical afterwards.
- Only `.md` is watched, matching `Corpus::list`. An editor's swap files, `.DS_Store` and the
  numbered temporaries vim leaves behind would each otherwise be a reindex.
- `notify` is pulled with `default-features = false` and `macos_fsevent`. The backend is chosen per
  platform regardless — inotify on Linux, `ReadDirectoryChangesW` on Windows — so the feature only
  settles which of the two macOS backends is used.

## Agent layer

`src-tauri/src/llama.rs` is the only place that speaks HTTP to a model.

- [`Client`] **refuses any base URL that is not loopback**, so a misconfiguration cannot turn into a
  hosted model reading the user's work. Proxies are disabled on the client for the same reason.
- `llama-server` speaks the OpenAI chat completions contract, so that is what this module models:
  `POST /v1/chat/completions`, tool calls whose `arguments` are a JSON **string**, and results
  returned under the `tool_call_id` that asked for them. The `tools` array is omitted from the
  payload when empty.
- Two shapes have to be tolerated on the way in, because llama.cpp emits both: a `content` of `null`
  where the model said nothing but a tool call, and `arguments` as an object rather than a string on
  some template paths. Both are normalised at the edge so nothing downstream has to care.
- `src-tauri/src/agent.rs` owns the system prompt and drops any `system` turn sent by the renderer —
  how the agent is instructed is not the frontend's to change.
- `agent::respond` is the orchestration loop: ask, run any `tool_calls`, append each result as a
  `tool` message, repeat until the model answers in words. It is bounded by `MAX_TOOL_ROUNDS` so a
  model that will not stop calling tools cannot spin forever.
- **A call the model only describes is asked for again, as a call.** Gemma 4 E2B sometimes answers
  "fetch_github_prs with state open" instead of making the call: 17 of 88 questions with only GitHub
  connected, 4 of 146 with everything connected. `tools::describes_a_call` looks at the first word of
  the _reply_, never at the question, and `respond` sends the same prompt once more with
  `tool_choice: required`. All 21 then made a call, for about 1.5 s on those questions and nothing on
  the rest. Requiring a tool on every question, with an "answer directly" one added, was no more
  accurate, and having the model pick from a lettered list was much worse (105 of 146 against 127).
- Answers **stream**. `Client::chat_stream` reads the server-sent events `llama-server` writes and
  `respond` forwards each piece to the window on the `agent-stream` event, tagged with the
  `requestId` the renderer generated. The finished answer is still returned from `ask_agent`, so a
  dropped event costs a frame and nothing more. A model this size writes at reading speed but takes
  tens of seconds to finish, and waiting for all of it before showing any of it is what made the app
  feel broken.
- A streamed **tool call arrives in fragments**: the name once, then the arguments a few characters
  at a time, with `index` saying which call each fragment belongs to. `PartialToolCalls` folds them
  back together, which is why a server that sends a whole call in one event and one that dribbles it
  out both work.
- An `Update` is one of three things: `delta` (append this), `restart` (what was shown turned out to
  be preamble to a tool call — discard it) or `tool` (a tool is running, so the wait has a reason to
  show).
- `llama::Options` rides in the request body, OpenAI-style. `max_tokens` is the ceiling on how long
  a question can take; `temperature` is low because these answers are about what the tools returned.
  Nothing a request carries can change how the engine itself is running.
- **"Waiting on you" is a different question from "your open work"**, and conflating them was a real
  wrong answer rather than a thin one. `github::Involvement` splits `author:@me` from
  `review-requested:@me`, and `assigned_issues` adds `is:issue assignee:@me`. The brief keeps them
  in separate buckets under separate headings, because a review somebody requested of you is a
  request and your own open pull request is not.
- **The catalogue is at 598 of D2's 600 tokens, with four tools.** `fetch_work_overview` took 81 of
  the headroom, so the next tool or parameter has to be paid for by trimming a description. It is
  there because the questions about all of someone's work ("what should I prioritise", "what did I
  complete yesterday") are not about one tool, and routing them by meaning was measured and
  refused: a "my work" description in the embedding router took "how do I prioritise a backlog?"
  and "write a standup process doc" with margins of 0.09 and 0.06, a false positive nobody sees.
  The model chooses the tool instead, which works only because the system prompt says it knows
  nothing about their work except through the tools: with thinking off, as Chief runs it, the same
  Gemma 4 E2B called a tool for those questions 1 time in 5 before that sentence and 15 of 15 after
  it, and invented pull requests and meetings the other times. A joke still takes no tool call.
- `work.rs` reads someone's work **live, from every source they have connected**, and none of them
  is special. GitHub pull requests and issues, Linear and Jira issues (open and recently
  completed), today's Outlook and subscribed-calendar meetings and unread mail all arrive as
  one-line strings under the same keys, so a user with only Linear gets the same answer shape as
  one with only GitHub. `sources.rs` is the readers: each returns `Found{items, connected,
answered, failed}`, which keeps "not connected" (silent), "nothing there" (said) and "could not
  be read" (reported under `not_read`) apart. The brief, `/items` and
  the standup read Linear and Jira here too, so a fix to a reader reaches all of them; a new read of
  either goes in `sources.rs`, never in the caller. **Nothing is capped for the model's convenience.**
  A read that came back full says so under `not_shown` rather than looking complete: a count where
  one is known, "at least N" or "there may be more" where the source stopped at its own limit
  (`Found::full`). The standup and `/items` say it in a sentence written in code.
  **Services are read at the same time; one service's own requests are not.** The work overview,
  the brief and `/items` join one future per service, so the wait is the slowest service rather
  than all of them added up, and GitHub's own guidance is to send its requests one after another.
  The order of the answer is set where the results are put together, never by who answered first.
  A new service gets its own future; a new read of a service goes inside that service's.
  **A period is the model's to name, and GitHub is asked with the date.** `fetch_work_overview`
  and `fetch_github_prs` take `days`; the model reads "past month" as 30 (measured on Gemma 4 E2B
  against the real catalogue: 30 of 30 right, and no tool call for "how do I prioritise a backlog?"),
  the code only clamps it to 1–92, and a period lifts the per-source limit from 8 to 60. The merged
  search carries `merged:>=DATE`, because search sorts by last update and "the latest 25, minus the
  old ones" answered a month with whatever fitted. The result says how far back it covers
  (`my_recently_completed_work_covers`), so "how far back did you look?" has an answer.
  **The router does not read merged pull requests.** It places a question by meaning and cannot
  read "past month" out of one, so a merged question read there had no period: the latest 25,
  cut oldest-first to a token budget that shrank with every follow-up (20, 15, then 7 entries
  measured), which looked like "nothing before 16 October". `routed` declines the Merged view and
  the model makes the call, naming the period. **A long list for a period is not handed back to
  the model.** `tools::period_listing` turns a merged-pull-request or completed-work result for a
  named period, longer than `BATCH`, into lines, and `write_listing` writes it through
  `sections.rs` — the tool result is otherwise trimmed to the same budget and the answer written
  in one request, which was cut off at the length ceiling. What triggers it is the period the
  model chose, never words in the question.
- **Anything long is written a section at a time, by `sections.rs`.** One request per section and
  eight lines per request (`BATCH`), the headings written in code, so a long queue costs more short
  requests instead of one answer that hits the length ceiling. Each batch is checked: a reply that
  names what its lines do not (`check::unsupported_by`), is empty, or was cut off is replaced by
  the lines themselves, and a line the model dropped (found by its pull request number, issue key
  or time) is put back. A part of one line is written in code without asking the model. The daily
  brief and the standup both go through it, which is why `Not listed: 3 more…` no longer exists
  and why the brief takes several short requests where it used to take one; the shared prefix is
  cached by llama.cpp, so the extra requests are cheap. The old scheduled refresh (`refresh_after`,
  `refresh_due`) is gone with the window it served: the brief lists the rest of the day, and
  meetings that have finished drop out when it is next read.
- **A standup is read live and not tied to GitHub.** `intent::standup` takes whatever sources are
  connected (the log is only the fallback when none could be read, and the answer says so), and
  `write_standup` uses the section writer. Done reaches back to the last working day, not seven
  days. Nothing to write is answered in code before the engine starts.
- **Answers are plain text.** The chat draws text as it is, so `src/lib/plain-text.ts` strips
  Markdown marks at display time, which also covers an answer still arriving; the system prompt
  asks for plain text too, but a small model forgets.
- `agent::Attention` counts the questions the user is waiting on. The engine decodes one request at
  a time, so the daemon reads this and steps aside rather than putting a background summary ahead of
  a person.
- `src-tauri/src/tools.rs` holds the catalogue and the dispatcher. A tool failure — bad arguments, an
  unknown name — is reported back to the _model_ as an `error` payload, not raised to the user: it
  can then explain itself or try something else instead of collapsing the conversation.
- Add a tool by writing its schema in `catalog()` and its arm in `dispatch()`. Keep the two in step
  via a shared name constant.
- Errors are user-facing: an engine that is not running, or one still reading the weights, says so
  in those words rather than surfacing a transport error. A body that stops arriving is classified
  rather than stringified — it used to reach the screen as `error decoding response body`.
- **An interrupted answer is kept, not discarded.** If the stream stops part-way, whatever arrived
  is returned with a marker saying so, on the same principle as the length ceiling. Only prose
  survives: a half-delivered tool call is truncated JSON, and an error the engine itself reported
  in the stream is it saying the answer is void, so both still raise. Measured in the product, the
  alternative was hundreds of words the reader had already watched arrive being replaced by a red
  box.

## Routing without a model

`src-tauri/src/intent.rs` is the blueprint's "Overseer", as code rather than a second model. On a
machine where prefill runs at 18–34 tokens a second, the largest optimisation available is not
calling the model at all.

- `route` is pure and total: a question in, an `Intent` or `None` out. `/brief`, `/prep` and `/log`
  match on the first word; everything else matches the **whole normalised question** against a
  written list of phrases, never a keyword found somewhere inside one. That is what keeps "how do I
  brief a client?" and "a brief history of Rust" out of the brief, and it is why the list is long
  and dull rather than clever.
- **A false positive is the failure mode to design against**, because it silently replaces the
  user's question with a canned answer and never says it did. A miss only costs what the question
  cost before this module existed. `refuses_everything_that_merely_mentions_a_trigger_word` is the
  test that keeps this honest; add to it before adding a phrase.
- **A routed intent that finds nothing steps aside.** An answer of "you have nothing logged" is
  indistinguishable, to the reader, from Chief having misunderstood them — so `answer` returns
  `None` and the tool loop takes the question after all.
- `/brief` **reads** today's brief and never regenerates it, on the same principle as
  `todays_brief`: writing one is a model call, and this is meant to be the free way to read it.
- Routing happens in `agent::answer_question` **before the engine is started**, so a question
  answerable from this machine's own disk does not first wait for a couple of gigabytes of weights to
  be read.
- **The app and the benchmark both call `answer_question`.** `ask_agent` adds only what belongs to
  the window: Stop, `Attention`, restarting the embedding router and the event each update goes out
  on. The benchmark used to have its own copy of the steps, so a change to one had to be remembered
  in the other. A new step goes in `answer_question`, never in `ask_agent`. The router and the recipe
  context are passed as futures, so a question that needs neither never wakes them.
- The tool catalogue's cap lives beside it, in `agent::tests::keeps_the_tool_catalogue_within_its_budget`:
  6 tools and 600 tokens. The tokens are the ceiling that bites — three tools already cost 477 — so
  the fourth tool is where it starts having an opinion. Raising either number is a decision about
  how much of every prompt is spent describing tools before the question is read.

## Telling the model what day it is

`src-tauri/src/clock.rs` puts the current local date in the instructions and the time after the question.

- A model has no clock: asked what shipped "last week" it answers against whenever its training data
  ended. The prompt therefore states today's date and spells out the ranges — this week, last week,
  the last 7 days, this month — because a 3B model does not do date arithmetic reliably.
- The clock read is `Local`, not UTC: "today" means the user's today.
- **The time goes last because the engine rereads everything after the first word that changed.** With
  the minute in the instructions, every question reread the dates, the tools and the conversation.
  Moving it cut the reading for a follow-up from 828 tokens to 452, and the wait for its first word
  from 10.7 s to 5.5 s on the 8 GB CPU machine. The
  sentence saying the time comes with the question has to stay: without it Gemma 4 E2B answered "What
  time is it?" with "I do not have access to the current time" six times out of six.
- It is worked out per question, so an app left open overnight does not still think it is yesterday.
- **Which of today's meetings is on, over or next is worked out in code** (`meeting_facts.rs`). Given
  the list and the time, Gemma 4 E2B named the first meeting of the day as the next one, and told in a
  sentence it still called the meeting under way "next". So today's meetings go to it in groups
  (`finished_today`, `in_progress_now`, `still_to_come`), an empty group says so in words, and
  `next_meeting` gives the wait but not the start: with both in front of it the model did the sum again
  and turned 50 minutes into 40. Tomorrow and the week stay one list under `events`.
- `describe` is generic over the time zone, so the ranges are tested at a fixed offset rather than
  against whatever clock the test machine keeps.

## Integrations

`src-tauri/src/github.rs` is the only code allowed to reach a host that is not this machine, and
only because the user connected the account. Requests carry the user's own token and go straight
from here to GitHub.

- Sign-in uses the **device flow**, not authorization code + PKCE. GitHub still requires a client
  secret to exchange an authorization code — PKCE protects the code but does not replace the secret,
  and GitHub "does not distinguish between public and confidential clients". A secret shipped inside
  a desktop binary is not a secret, so the device flow, which needs none, is the only honest option.
  This is a deviation from RFC 8252 by GitHub rather than by Chief, and it is what GitHub's own `gh`
  does — `cli/oauth` tries the device flow first. Outlook is already the RFC 8252 flow, and GitHub
  joins it when GitHub supports public clients: REC-61, and §9 of the plan, hold the evidence.
- **Chief opens the verification page with the code already in it.** RFC 8628 has a field for that
  and GitHub does not send one, so `github::prefilled` builds the URL from a query parameter GitHub
  honours but does not document. That is why the code and the plain address stay on screen and the
  renderer falls back to the bare page: a prefill withdrawn costs a keystroke, not the sign-in.
- The client id comes from `src-tauri/src/oauth/registration.rs`, which is the one place either
  provider's registration is decided. It is **not a secret** — a device-flow client id and an Entra
  public-client id are both public by design — but it does have to exist, and neither GitHub nor
  Entra offers dynamic registration to mint one on the spot. So the only question is where it comes
  from, and there are **three layers, most deliberate first**: `CHIEF_GITHUB_CLIENT_ID` in the
  environment, then one the user pasted in Settings, then whatever the release baked in from the
  repository _variable_ of the same name. Because of the third, nobody installing Chief has to
  register anything; because of the second, a build that shipped without one is not a dead end, and
  an organisation can sign in against its own OAuth app or Entra registration without a rebuild.
- **The client id is shown back to the user**, unlike the Linear key or a calendar address. Those
  are hidden because holding one grants access; a client id grants nothing on its own, and the user
  cannot otherwise tell which registration they are signed in against.
- **A release cannot compile without one.** `build.rs` panics when `CHIEF_REQUIRE_CLIENT_ID` is
  set and `CHIEF_GITHUB_CLIENT_ID` is not; the release workflow sets the first on the bundle step.
  The workflow's older guard checks the repository _variable_ before anything is compiled, which is
  fast but proves only that the variable exists — this one runs inside the compilation, so nothing
  is left between it and the binary. It exists because 0.4.0 shipped a Windows build whose sign-in
  reported that it had no client id, and no mechanism between a set variable and that binary was
  ever identified.
- `option_env!` **is** tracked by cargo — rustc writes an `env-dep:` line into the dep-info and
  changing the id recompiles the crate, which was measured rather than assumed. The
  `cargo:rerun-if-env-changed` lines in `build.rs` are there for the reads the build script itself
  makes, which are not tracked that way.
- `Client::against` — the constructor that points at another host — is `#[cfg(test)]`, so a release
  build cannot be aimed anywhere but GitHub.
- Chief requests the `repo` scope. That is read _and_ write across public and private
  repositories, which is broader than it needs — but GitHub gives OAuth apps no read-only scope for
  private repositories, and `repo:status` grants no pull request access at all. A GitHub App with
  fine-grained permissions is the way to narrow this.
- Expiring user access tokens are supported. `src-tauri/src/session.rs` renews a rejected token and
  retries once, storing the rotated pair. GitHub requires a client secret to refresh _unless_ the
  token came from the device flow — which is how Chief signs in, so no secret is involved.
- Every GitHub read goes through `Session`, not `Client` directly, so renewal is not something each
  caller has to remember.
- **An account's sign-in is renewed once at a time.** A refresh token works once, so of two reads
  refused together (a question and the background pass) the second would spend a used token and be
  told to reconnect. It waits for the first, sees the stored token has changed and uses that. The
  lock is per account, so a provider that never answers holds up nobody else's.
- Tokens live in `integrations`, one row per service; reconnecting replaces the row. They are stored
  as plain text in the local database, protected by the OS user account rather than by encryption.
  Moving them to the OS keychain would be a genuine improvement.
- `tools::Context` carries the pool and the GitHub client, so tools are testable against an
  in-memory database and a stub server rather than a live Tauri app.

## Proposed actions

`src-tauri/src/propose.rs` drafts the thing before the user asks; `proposed.rs` keeps what became
of it. The item is one of the user's own open pull requests that has been sitting, and the draft is
a short message asking for a review.

- **Off until the user turns it on.** `propose.review_nudges` in `settings` is absent by default and the daemon calls `run_if_enabled`, which reads nothing and asks nothing while it is. A message about a colleague that nobody requested reads as pressure on them, so the quiet default is the product decision. The box is in Settings under "Your profile"; `drafts_nothing_until_the_user_turns_it_on` was proven to fail with the gate removed.
- **Nothing here sends anything, and that boundary is a test.**
  `never_reaches_the_network_to_draft` asserts every request the pass makes to GitHub is a `GET`,
  having first asserted the request list is not empty — a loop over nothing passes without checking
  anything, which would be a broken stub dressed up as proof.
- **The prompt runs people, then writing style, then examples, then the item.** Who these people
  are frames how to address them, how the user writes frames the words, and the thing being written
  about arrives last. `reads_the_team_and_the_style_before_the_item` asserts the three appear in
  that order in what was actually sent. The order is kept because it was measured: four orders on
  six models were within noise of each other, and the two rerun once names were checked against the
  people the draft was given (this order and item-first) still were, so it is a convention and not a
  requirement. What did matter was the check: it accepts only names from the people block and never
  ones a kept example happened to contain.
- **People and style come from rows of facts, not from files.** `propose.rs` asks `facts.rs` for the
  reviewers of this pull request's own repository (at most four, most frequent first) and for the
  user's style facts, so a draft pays for the few rows about it and each line says where it came
  from and when. A name in the draft is accepted only if it is in those rows.
- **One item per pass.** A draft is a model call, and a machine that woke to nine stale pull
  requests would spend minutes of engine on work nobody asked for while the user waits behind it.
  The pass yields to `Attention` between accounts and between items, like the daemon's own.
- **The model is asked before anything is written.** A refusal therefore leaves no half-written
  draft and no orphan row, because neither had been created yet — verified by moving the write
  earlier and watching the test fail.
- Dedupe is the unique index on `(source, account_id, dedupe_key)`, and it deliberately excludes
  `status`: a **dismissed** proposal has to keep occupying its slot, or the next pass drafts it
  again and dismissing it reads as having done nothing.
- The body is a file in the corpus and only its state is in SQLite, so a draft the user edited in
  their own editor is the one on screen. A proposal whose file has gone is dropped from the list —
  deleting the file is a reasonable way to say no.
- `refine_draft` is the **single-shot transformation path**: no tools, no history, no corpus, one
  message. It is the cheapest call Chief makes and the one the user feels most, because they make
  it repeatedly while looking at the result. `sends_nothing_but_the_instruction_and_the_draft`
  keeps it that way.

## Facts about the user and their people

`src-tauri/src/facts.rs` holds what Chief knows as rows: `about / what / scope / value / count /
total / source / seen_on / origin`. `profile.rs` counts them from the user's own work; `propose.rs`
reads them. They replaced two free-text markdown files, because a line of prose has no source, no
date and no count, so the only thing that could read it was string matching and nothing could say
when it had gone out of date.

- **Three owners of a row.** `counted` is Chief's and a recount replaces it. `yours` was typed or
  edited in Settings and no recount touches it. `hidden` is a counted row the user deleted, kept
  invisible so the next recount does not put it back. `a_recount_never_overwrites_what_the_user_wrote`
  and `a_row_the_user_deleted_stays_deleted_through_a_recount` guard that, and each was proven to
  fail with the guard broken.
- **Editing is in Settings, not in a file.** The facts card lists every row, says where and when it
  was counted, and lets the user add, correct or remove one. Drafting no longer reads
  `writing_style.md` or `team_structure.md`; briefs still read them as background, so they stay in
  the corpus and are not touched.
- **Counted, not inferred, and nothing runs without being asked.** `plan` says what would be read,
  including that reviews cost one GitHub request per pull request (the last 30), and `bootstrap`
  runs only when the user presses the button. Style is arithmetic over the descriptions of the
  user's last 20 pull requests; reviewers are everyone who submitted a review on the last 30, once
  per pull request, minus the user, bots and unsubmitted reviews; meetings are recurring attendees.
  No model is called.
- **A recount is one transaction.** It deletes Chief's rows of the kinds it is about to rewrite and
  inserts the new ones together, so a failure half-way leaves the old rows. An unreachable GitHub
  returns nothing at all rather than an empty list, so it cannot wipe reviewers counted before.
- **The key is lower-case handle and lower-case `owner/name`.** `acme/api` never matches
  `acme/api-gateway`. The same person under another tool's name is a different row until the alias
  work lands; two rows for one human is harmless, one row for two humans names the wrong person.
- **Recounted once a day by the daemon, so the facts move with the work.** `profile::recount_if_due`
  asks "has today been counted" (`facts.recounted_on` in `settings`) rather than keeping an interval,
  for the reason the brief does: it is correct across sleep and a machine that was off. It is the
  same arithmetic as the button, so it replaces counted rows only; it steps aside while a question
  is in flight; and the day is recorded only on success, so an unreachable GitHub is retried next
  pass. It never _starts_ counting: it runs only once the user has pressed the button themselves, so
  rule one of `profile.rs` (the first reading of their work is theirs to ask for) still holds. The
  three guard tests (`does_not_recount_twice_in_a_day`, `never_starts_counting_for_someone_who_has_not_asked`,
  `does_not_recount_while_somebody_is_waiting_on_an_answer`) were each proven to fail with their check
  disabled. The button stays for counting on demand. A line older than 90 days still says it may be out of date.

`github::PullRequest` carries `body` for style counting and nothing else. It is
`#[serde(skip_serializing)]` so it cannot leak into `as_tool_entries` — a list of pull request
bodies would swamp the prompt budget, and the model does not need one to say what is waiting.

## The team view

`src-tauri/src/team.rs` answers `/team` for somebody whose work is other people's work: open pull
requests waiting on review for the people and repositories they list.

- **People first.** A manager answers for their reports and for what those reports deliver, and a
  report may land one feature across repositories the manager has never listed. A person's open
  pull requests are found with `author:<login>` across every repository the token can see, so
  nobody has to know where the work is. A repository list is for a codebase a team owns.
- **Opt-in, and a file.** Nothing is read until `team.md` in the corpus lists someone (`- handle`
  or `- Name = handle`) or somewhere (`- owner/name`). The first `/team` creates the file with its
  example inside an HTML comment (`people::outside_comments` hides comments from the parser), and
  an unlisted file costing no request is a test. A line is read by what it is, so a file of bare
  `owner/name` lines works.
- **Only what the user's own token can see.** One GraphQL search per person or repository, at most
  10 people and 5 repositories, 50 pull requests each. GitHub's search answers something the token
  cannot read with no pull requests, so an empty answer says it may be either.
- **Counted in code.** Groups, order and ages come from the data; no model is called. A pull request
  with no decision but a review already given is "reviewed", not "waiting". People are named when
  `team.md` or a confirmed line in `people.md` gives a name.
- **`/1on1` is the same list, read per meeting.** The day's meetings come from the work log, as in
  `/prep`; a meeting is matched to a person only by the **name** beside their handle in `team.md`
  (`- Dana Vance = dvance`) or confirmed in `people.md`, appearing whole in the meeting. A handle
  alone is never matched, because it is not what a calendar says and a wrong name beside somebody's
  work is worse than no sheet. Each matched person costs two searches (merged in the last 14 days,
  and open), once however many meetings they are in; an unmatched meeting costs none.
- A repository or login is checked (`github::is_repository`, `is_login`, and the `YYYY-MM-DD` date) before it goes into the
  search query, because a value that could carry another qualifier would read somewhere the user
  never listed.

## The work-items view

`src-tauri/src/items.rs` answers `/items`: what is assigned to the user across GitHub, Jira and
Linear, whichever of them are connected, and how it is going.

- **One shape, no source assumed.** A Linear issue, a Jira issue and a GitHub issue all become an
  `Item`; a source that is not connected is absent, and one that is connected and fails is named
  under the report rather than read as empty. A user with only Linear gets the same report as one
  with all three.
- **Worked out in code, worded by the model, checked against the facts.** Sections are Blocked,
  Overdue or due this week, In progress, Not started, then the user's open pull requests tied to no
  item, under a "Needs attention" headline counted by the same rules. Each item's line carries what
  moved in the last 7 days, when it was last touched (the newest of the tracker's own update and its
  pull requests'), what blocks it and since when, and an **Outlook** from a rule: overdue, at risk
  (blocked, not started with a date inside a week, or quiet for a week with a date inside two), on
  track, or unclear. The reason is in the sentence, and an item with no date gets no forecast.
  Every number and date is computed before the model sees the line, because `check::unsupported_by`
  refuses an answer containing one the lines do not.
- **Where the history comes from.** Linear's `history` and relation `createdAt`, and Jira's
  changelog (REST only: the Remote MCP search does not ask for it, and an absent history is never
  read as a quiet week). A blocker the tracker never dated is said to be undated, not given a date.
  Jira's block is read from the changelog's own sentence ("is blocked by KEY"), tested against a
  stub and not a live site.
- **Measured on Gemma 4 E2B, and the measurement changed the design.** First version: the model
  wrote a block date for a pull request that was merely held up (the date was real, in the line, so
  the check could not see it), refused outright on a line with no Outlook, and garbled a section of
  one line. Now a pull request is its own sentence, the prompt names the Outlook only where there
  is one, a one-line section is written in code, and a line opening with a ticket key is looked for
  by that key (`sections::marker`). A check on values cannot see a true value in the wrong place;
  that is why the facts are phrased so each date has one obvious owner. ~30 s for two requests on a
  4-core x86 box; slower on the Mac mini.
- **Nothing streams.** A batch is held until the check has read it, so the answer arrives whole;
  if the engine cannot be reached the same facts are shown as found.
- **`/items team` is the same report for each person in `team.md`.** GitHub is read by handle (their
  open pull requests with checks, review decision and unresolved threads, and their assigned
  issues); Linear and Jira only by the **exact name written beside the handle**, found with a
  `name` variable on Linear and a user search on Jira that yields an account id, and only the id
  goes into the JQL. A name two people share (Linear) or that is not exactly one active person
  (Jira) reads as nothing and says so, because a wrong name beside somebody's work is worse than no
  sheet. A handle with no name is read from GitHub only and the report says Jira and Linear were not
  searched. **Jira over the sign-in route cannot do this**: looking a person up by name is not one
  of the deterministic Remote MCP tools, so those accounts say they need an API token. The headline
  lists each person's counts. Tested against stubs for Linear and Jira, not a live workspace.
- **A pull request belongs to an item** when Linear attached it (read from the address, not from
  Linear's own source label) or when the item's key appears in the pull request's title or
  description as a whole word, which is how Jira's GitHub integration matches them. Jira's own
  development links come from an undocumented endpoint and are not used. `ENG-1` never matches
  `ENG-12`, and a test proves it.
- **Linear's items are read in pages of 25, up to 100** (`ITEMS_LIMIT`). They come most recently
  updated first, so stopping at one page left out exactly the overdue ticket nobody has touched.
  In pages because each item brings its history and relations, and Linear refuses a query that
  costs too much.
- **Linear's detail is its own query.** `ITEMS_QUERY` is separate from `ASSIGNED_QUERY` on
  purpose: a field Linear does not recognise fails the whole request, and the brief and the work
  overview read the other one. It has been tested against stubs, not a live workspace.
- **Jira's extra fields ride the existing search** (`SEARCH_FIELDS`): a field a site does not
  have is left out of the answer and does not fail the search. Blocker links are matched on the
  link type's name or its "is blocked by" wording, because sites rename link types.
- **Routing was measured and refused.** A tickets choice in the embedding router could not tell
  "my tickets" from "tickets as a topic" ("What is the difference between Jira and Linear?" won
  at a margin of 0.15, above most correct questions) and took GitHub questions as well, so the
  view is a slash command rather than a route.

## Calendars without a sign-in

`src-tauri/src/ical.rs` parses iCalendar; `src-tauri/src/calendar.rs` fetches it. Together they are
a calendar that needs no OAuth application, no registration and no administrator consent — the user
pastes the address their provider already publishes.

- **The address is a credential.** A subscription link grants read access to somebody's whole
  calendar to anyone holding it. It is stored in `integrations` beside the OAuth tokens, and
  **never logged, never put in an error, never shown once saved** — `calendar::Error` has four
  variants and not one of them carries the URL, which a test asserts.
- **The first outbound host the user chooses.** Everywhere else Chief talks to a constant. Here a
  person types it, so it takes the care `weights.rs` takes: HTTPS only, every redirect required to
  stay HTTPS, no other service's credential attached, no proxy. `webcal://` is rewritten rather
  than refused, because that is the scheme providers actually hand out.
- **No new tool.** Subscriptions merge into the same `microsoft::Event` the Outlook path produces,
  so a brief never knows which kind of calendar an entry came from. The catalogue stays at 3 tools:
  it is at 477 of D2's 600-token cap, so a fourth would break it.
- **`ical.rs` is pure**, which is where the mistakes are. Line folding, escaped text, `TZID` against
  the file's own `VTIMEZONE`, all-day dates, cancellations and `RRULE` expansion are all tested
  without a server.
- **What it does not support is written down at the top of the module** and should stay that way. A
  rule it cannot read is treated as the one-off the event was defined as — showing a meeting on a
  day it does not happen is worse than missing a series.
- **A series is expanded in the clock it was written in, then moved to the reader's.** One offset for
  a whole series is an hour out for half the year. Outlook's times get the same care from the other
  end: Graph reads a bare time as UTC and answers in UTC, so `microsoft::Client::events` converts
  both ways and leaves all-day events, which are dates, alone.
- **A malformed fixture is a folded line.** A stray leading space in a test calendar is a
  continuation to RFC 5545, so it silently glues `SUMMARY` onto the line above and the parser gets
  blamed. `calendar_file()` is built from a list of lines for exactly this reason.

## Linear, read with a pasted key

`src-tauri/src/linear.rs` is the simplest integration Chief has, deliberately.

- **No OAuth at all.** Linear issues personal API keys, and Chief only reads what is assigned to one
  person, so there is no `Provider`, no PKCE, no loopback listener and no renewal — a header on one
  request. An OAuth application would be right only if Chief acted on behalf of a workspace.
- **The key is a credential and never comes back.** Stored beside the OAuth tokens, and like the
  calendar subscription address it is never logged, never in an error and never returned to the
  frontend. `linear::Error` carries no key, which a test asserts. The field is `type="password"`.
- **A personal key has no read-only kind**, so it carries read _and_ write. The Settings card says
  so out loud, for the same reason the `repo` scope should.
- **One GraphQL query**, asking for exactly the fields the brief renders. `viewer` comes back with
  the issues rather than from a second call: a key that cannot name its owner cannot read issues
  either, so one round trip both validates and reads.
- **Open means `completedAt` and `canceledAt` are null**, never a workflow state called "Done".
  Every workspace renames its states; none of them can rename those two fields.
- **GraphQL answers 200 with an `errors` array**, so status alone is not enough — `read` inspects
  the body and separates an authentication failure, which is the user's to fix, from anything else.

## Jira and Confluence, two ways in

`src-tauri/src/atlassian/` is the odd one out, and the module docs carry the evidence because the
mechanism is undocumented. `mod.rs` reads Jira over Atlassian's Remote MCP server, which registers
Chief per installation; `rest.rs` reads Jira and Confluence over Atlassian's own REST API with a
token the user pastes. **`integration_accounts.credential_kind` decides which**, per account, and
`recipe::route` is the pure function that reads it.

- **Classic 3LO is impossible, not merely awkward.** Atlassian's discovery document offers
  `client_secret_basic` and `client_secret_post` and no `none`, so every 3LO client is confidential.
  PKCE does not rescue it: there it hardens the code exchange on top of client authentication rather
  than replacing it. A secret compiled into a distributed binary is not a secret.
- **The Remote MCP server runs a different authorization server, and that one takes public
  clients.** So Chief registers itself per installation against a `registration_endpoint` Atlassian
  does not document. Nothing is baked in and nothing is shipped. Re-verified 2026-09-08; the
  fetched facts and the date are in the module docs, because there is no page to cite.
- **The issuer now advertises `client_id_metadata_document_supported`**, the successor MCP's spec
  prefers over registration. It is worse here: a Client ID Metadata Document must be hosted at a
  stable HTTPS URL the client controls and that URL _is_ the client id — a permanent off-machine
  dependency for an app whose claim is that none of it exists off the user's machine. If
  registration is withdrawn, the fallback is the pasted API token, not this.
- **Registration happens per sign-in, after the loopback port is bound**, so the redirect URI
  registered names a port the process already holds. RFC 8252 §7.3 requires any port to be accepted
  on a loopback redirect; nothing says an undocumented endpoint follows that rule. The minted id is
  stored on the account, and `session.rs` now prefers `integration_accounts.client_id` over the
  configured registration — one OAuth client cannot exchange another's refresh token. That column
  had never been written before this.
- **Deterministic tools only, as an allowlist.** `searchAtlassian` and `fetchAtlassian` are the Rovo
  natural-language layer; calling either would send the user's typed question to Atlassian, and
  `Sidebar.tsx` promises on every screen that nothing they type leaves this machine. `DETERMINISTIC`
  is checked before a request is built, and the test proves the refusal costs no request by making a
  legitimate call afterwards — the first version passed with the check moved _after_ the send.
- **Client capabilities are empty**, asserted against the bytes that go out rather than against the
  constant. A server holding `sampling` can run its own agentic loop on the user's local model.
- **Read-only is enforced at the authorization server**, because Atlassian's write scopes sit on the
  same resource as its read scopes. Asking for none of them makes it a property of the grant rather
  than a promise about this code — strictly better than the `repo` scope Chief settles for on
  GitHub. D4 is where forfeiting it would be argued. **Confluence's scopes are still deliberately not
  requested**: a consent screen naming access no code path uses is what `repo` is criticised for
  here, and the Confluence read that now exists is on the token path, which does not consent to
  scopes at all. The scope and an MCP-side read land together or not at all.
- **Discovery is followed for its paths, not for where it points.** The issuer is compared as a whole
  origin against `auth.atlassian.com` before its metadata is fetched — scheme included, so
  `http://` is not the same host over a transport anyone can rewrite. One MCP server surveyed for
  the design spec published forged metadata naming an issuer it did not own.
- Jira issues join the brief beside Linear's under one heading, because they answer the same
  question — but they are two fields in `Gathered`, so a brief built from Jira alone does not report
  its source as Linear.
- **A failed request says which host and why.** The module shipped with ten call sites that threw
  the cause away with `map_err(|_| Error::Transport)`, so a name that does not resolve, a
  certificate that does not verify, a firewall and a 404 all reached the screen as "Atlassian could
  not be reached" — true, and useless to the person reading it or the next one debugging it.
  `Unreachable` now carries the host and the transport's own words (`because` walks the source
  chain, since reqwest's outer message is "error sending request for url" every time), `Answered`
  carries a status, and both are written to stderr so `tauri dev` shows them. The token is never in
  either: a `reqwest::Error` holds a URL and an I/O cause, never headers, and
  `a_failed_request_never_renders_the_token_it_carried` drives a real failing request with a real
  token rather than trusting that.
- **A certificate failure is its own error, because it is the one that was reported.** On the
  machine that hit it, corporate DNS resolved `mcp.atlassian.com` to `185.166.141.x` — not
  Atlassian's `104.192.142.x` — and Windows refused the substituted certificate with
  `CRYPT_E_NO_REVOCATION_CHECK`, while `api.github.com`, which was not redirected, answered 200.
  "Could not be reached" sends somebody to check their wifi; `Untrusted` names the certificate and
  says something on the network may be inspecting HTTPS. **Chief offers no way to skip
  verification and must not grow one** — an intercepted connection to a host holding somebody's
  Jira is exactly what verification is for. The classification is matched on the transport's text,
  since that is all a `reqwest::Error` offers, and it lives in a pure `Error::from_transport` so
  the branch is provable: the first version had a test for the matcher and a test for the wording
  and nothing joining them, and disabling the branch entirely left the suite green.

### The token path, for when the MCP server is not reachable

`src-tauri/src/atlassian/rest.rs`. The MCP route can be taken away by somebody who is not the
user — the server is part of Rovo, so an administrator switching that off ends it, and the
intercepting proxy above ends it just as completely. When it has been, no amount of retrying
helps, so there has to be a second way in.

- **It is worse, and it is offered second.** A pasted token cannot be scoped, has no read-only
  kind, and is revoked at Atlassian rather than here — everything the MCP grant does better. So
  the Settings card folds it away behind one click under the sign-in button, and says in those
  words that it carries everything its owner can already see. The same sentence Linear's key gets,
  for the same reason.
- **Three fields, because Basic auth is `email:token` and the site is the user's own.** A token
  says nothing about which Jira to send it to. `rest::site` normalises what people actually type —
  a bare `acme`, `acme.atlassian.net`, or a URL pasted out of the address bar with a board path
  still on it — into one origin.
- **Atlassian Cloud only, and that is a decision rather than an oversight.** Data Center and Server
  take a _Personal Access Token_ — a different object from a Cloud API token — as
  `Authorization: Bearer`, with no email. Adding it is small and is left out because nobody can
  test it here, which is recorded in §9 of the plan. `site` still accepts a custom domain and must
  keep doing so: **a Cloud site can be on one**, so the host name does not tell the products apart,
  and narrowing to `.atlassian.net` would lock out Cloud customers to catch a case Chief does not
  claim to serve. A Data Center host is accepted and refused at the first request.
- **`http://` is refused rather than upgraded.** The calendar rewrites `webcal://` because that is
  the scheme providers hand out; nobody hands out an `http://` Jira, so upgrading it would hide a
  mistake rather than fix one. A port or an `@` is refused too: both are ways to make an address
  read as one host and reach another, and this is an address a person types with a credential
  behind it.
- **The credential is a header, never a query parameter**, on both verbs. A URL is logged by every
  proxy it crosses; a header is not. `never_puts_the_credential_in_the_url` covers the GET as well
  as the POST, because `pages` already builds a query string and one more pair there looks like
  the others.
- **Jira's old search endpoint is gone.** `POST /rest/api/3/search/jql`, which pages on a
  `nextPageToken` and reports no total; `GET /rest/api/3/search` answers 410. Confluence's path
  includes `/wiki`, and the URL it returns for a hit is relative to that rather than to the site.
- **Open is `resolution = EMPTY`**, never a workflow state called "Done", for the same reason
  Linear's is `completedAt`/`canceledAt` being null: every workspace renames its states and none
  of them can rename that.
- **Confluence failing does not cost the Jira half.** They are separate products and separate
  permissions on the same token, so `sources::jira` and `sources::confluence` read them apart. Pages land under
  their own heading — the brief already reports which sources had something to say.

## Background daemon

`src-tauri/src/daemon.rs` keeps the work log current: ask GitHub what the user merged, ask the local
model to turn each merge into a one-sentence achievement, and write it to `work_logs`.

- It runs shortly after launch and then on an interval. A failing pass is never fatal — GitHub may
  be unreachable or the engine may still be loading — so it reports and tries again next time.
- **The engine is started by the work that needs it, not by the pass.** Only writing the brief and
  drafting a review request ask the model anything, so `wake` is called just before each and nearly
  every pass leaves the model's memory alone.
- The monthly journal is written once a day (`journal.rolled_up_on` in `settings`), only where a
  month has changed, and never over a file the user has edited: what Chief wrote last is remembered
  as a hash.
- Every pass is **idempotent**: entries carry the pull request's identifier in `external_id`, and
  the unique index added in migration v2 means the same merge is never logged twice. Entries the
  user writes by hand have no `external_id`, which is why that index is partial.
- Work already in the log is skipped _before_ the model is asked, so a caught-up pass costs nothing.
- A pass stops between items when `Attention` says the user is waiting on an answer. The rest keeps
  until the next pass; their question is worth more than the log being current.
- If summarising fails, nothing is written for that item. Writing an unsummarised row would mean it
  is never revisited, since the dedupe key would already be present.
- `run_once` takes a `Context` rather than an `AppHandle`, so a whole pass runs in tests against an
  in-memory database and stub GitHub and engine servers.

## Staying open when the window closes

`src-tauri/src/background.rs` keeps the process alive after the window closes, which is what the
daemon, the watcher and the brief were written for: a brief is meant to be waiting when the user
opens Chief, not started by opening it.

- **Closing hides; Quit is in the tray menu.** The menu is Open, Sync now and Quit. Quit goes
  through `app.exit`, so `RunEvent::Exit` still stops the engine. The engine's idle timeout
  already gives the model's memory back, so what stays resident is a small process and a hidden
  webview.
- **The first close asks.** The choice lives in `settings` under `window.keep_running` and is
  absent until the user has made one. That absence is what makes the first close a question
  rather than a default. The renderer shows the question (`CloseQuestion`) and Settings can change
  the answer. A second close in the same process takes the default without asking, so a renderer
  that cannot show the question costs one click and never the ability to close the window.
- **No tray, no hiding.** On Linux the tray library is loaded at run time and the crate _panics_
  when there is none, so the build is wrapped in `catch_unwind` and a machine without one quits
  on close exactly as before. `decide` is pure, and
  `a_machine_with_no_tray_quits_whatever_was_chosen` guards it.
- **Launching Chief again shows the one already running.** `tauri-plugin-single-instance` does this
  on Windows and Linux, and `RunEvent::Reopen` does it on macOS. It is also the only way back on a
  Linux desktop whose tray exists but is not shown (GNOME without an extension), because nothing
  can tell from inside the app that the icon is invisible.
- **Launching at login is opt-in, and off until the user turns it on** in Settings. It lives in
  `src-tauri/src/login.rs`. The operating system's own entry is the only record of it, so the
  switch reads it back rather than trusting a stored copy. The renderer is not granted the
  plugin's permissions; the switch goes through `set_launch_at_login` like any other setting. A
  login launch passes `--launched-at-login` and hides the window it opened with, unless there is
  no tray, in which case the window stays open (`starts_hidden`). The window from
  `tauri.conf.json` is shown by default and hidden on that condition, rather than the other way
  round, so a mistake here opens a window at login rather than leaving a Chief nobody can find.
- **An entry left behind by an uninstall does nothing.** Chief's code is gone by then, so each
  platform covers it where it can. On **Windows** the installers do it: Tauri's NSIS uninstaller
  deletes the `Run` value, `windows/hooks.nsh` deletes the Task Manager `StartupApproved` value
  beside it, and `windows/login-entry.wxs` deletes both for the MSI, which deletes neither. None
  of them do it on an update, or every upgrade would turn the setting off. **Linux** and
  **macOS** have nothing that runs at uninstall for a file in somebody's home, so Chief writes
  those entries itself rather than through the plugin: the Linux `.desktop` file carries
  `TryExec`, which makes the desktop ignore it once the program is gone, and the macOS Launch
  Agent opens Chief with `open -b <bundle id>` rather than by path, so a deleted app is not found
  and a moved one still is. `login::refresh` points an existing Linux entry at the running copy
  on every launch, because an AppImage carries its version in its file name. The CI app build
  bundles the Windows installers, not just the app, because nothing else compiles those two hooks.
- **Never set `bundle.publisher`.** Tauri's NSIS installer files where Chief is installed under
  `Software\<publisher>\Chief`, and the publisher it uses when none is set is the second part of
  the bundle identifier (`scottmallinson`). Setting one moves that key, so an upgrade cannot find
  the folder of the copy it is replacing, runs the old uninstaller with an empty `_?=` and stops
  with "Error launching installer". 0.24.0 to 0.26.0 shipped with it set and could not be
  installed over an earlier version. The name shown in Add or Remove Programs is therefore
  `scottmallinson` until a migration exists.

## First-run setup

`src-tauri/src/setup.rs` answers one question for the frontend: can this machine answer anything
yet? `check_readiness` reports whether the weights are on disk and what `/health` says — `ready`,
`loading`, or `down`. `download_model` fetches the weights and then starts the engine on them,
forwarding progress to the renderer as `model-download-progress` events; `start_engine` starts one
and waits until it can answer.

- `App` renders `SetupView` instead of the shell until the model is here and the engine is ready,
  with a "Skip for now" escape.
- There is only one thing left to install, because the engine ships with the app. That is the whole
  benefit of llama.cpp over Ollama here: a gigabyte-scale runtime with its own GPU stack and system
  service could not be bundled, and a 30 MB CPU server can.
- `loading` is a state, not a failure. The setup screen shows it as "Starting…" and re-checks itself
  until it resolves, because reading a couple of gigabytes takes a few seconds and telling the user
  it failed would be wrong.

## Model weights

`src-tauri/src/weights.rs` owns the GGUF file: where it belongs, and how to get it the first time.

- The download is **the only outbound request in the app that is not to a host the user connected**.
  It goes to one pinned HTTPS URL on `huggingface.co` with no token, no cookie and no body. Every
  redirect hop is required to stay on HTTPS.
- It **resumes**. Two gigabytes is too much to throw away because a connection dropped, so a partial
  download lands in a `.part` file beside the destination and a retry sends a `Range` header. A host
  that ignores the range answers 200 rather than 206, and the part file is started over rather than
  appended to.
- The finished file must match the **SHA-256** pinned beside its address (`Model::sha256`) before it
  is renamed into place. It is read back off the disk rather than hashed as it arrives, so a resumed
  download is checked whole. A login wall, a truncated transfer and a swapped file all fail the same
  way, and the part file is deleted, because the next attempt would otherwise append to it. A model
  already on disk from an earlier version is not checked again. The engine's archives are held to the
  same rule by `FINGERPRINTS` in `scripts/fetch-llama-server.mjs`, so moving the pinned build means
  replacing that table.
- Progress is reported every few megabytes, not every chunk: a progress event per packet is
  thousands a second and tells the user nothing more.

- **Both tiers run Gemma 4 E2B** (`weights::GEMMA`); the tier decides only the context window. It
  was chosen over seven other models on the 8 GB Intel Mac mini: top score (95.4 to 96.6 over
  four runs), no invented content on a day with nothing in it, 0 of 480 runs swapped from a clean
  start. The pull request that made the change carries the whole benchmark record. What was not
  measured is Apple silicon, Windows and Linux, and `tool-reviews` tool-call validity was 88%
  (bar 90%) in one of four runs.
- **A second, optional download: EmbeddingGemma 2 Q8_0 (`weights::EMBEDDER`, 310 MB).** It is fetched
  after the main weights, from the same host under the same rules, and a failure never fails the
  download the user asked for. `embedder.rs` starts it as `llama-server --embedding` on loopback
  port 11436 and registers its address once it answers `/health`; `router::configured` reads that.
  With no weights, no server binary or a server that will not start the router is simply off and
  the tool loop runs as before. `CHIEF_ROUTER=off` switches it off by name; `CHIEF_ROUTER_URL`
  still points Chief at a server of the user's own and stops `embedder` starting one. **A server that
  has stopped is started again by the next question** (`embedder::revive`, a health check on
  loopback, 0.3 ms); that question goes to the tool loop rather than waiting. Only one that had been
  answering is started again, so one that cannot start is not tried every time.

## The design system

**Chief design system 1.0 — "Instrument".** Software that will be read by a security team should
look like an instrument, not a campaign. The whole system lives in `src/styles/globals.css` plus a
handful of components; nothing here is decorative, so a change to one of these numbers is a change
to the system rather than to one screen.

- **Four principles.** On-device is the headline, stated in words rather than implied by a padlock.
  Declarative, never chatty. Instrument, not poster — flat fields, hairline rules, one shadow level,
  no gradients. Always show the work.
- **Five colours.** Graphite `#14171A`, paper `#F4F5F3`, slate `#2C5C7A`, verified `#3F6B4F`,
  attention `#B8761F`. Grey does everything else. Both token sets are complete and carry equal
  weight; `index.html` ships with `class="dark"` on `<html>`, and removing it gives the light one.
  Amber is the only colour that changes role between themes: on paper it fills and `#8A5510` carries
  the text, on graphite `#D9903A` does both — which is why every signal colour has a `-surface` and
  a `-text` token beside it. Chips are always a tinted fill with dark text, never solid colour
  behind 11px type.
- **Two faces, bundled.** Instrument Sans for everything, IBM Plex Mono for machine facts — ports,
  models, codes, paths, timestamps, counts, never prose. They come from `@fontsource*` packages and
  are served from the app itself: the CSP allows `font-src 'self'`, and a design system that phones
  a font CDN on launch would break the one rule this app has. An e2e test asserts the app fetches
  nothing off its own origin.
- **Sizes are fixed.** Type is 10, 12, 14, 16, 20 — nothing between and nothing above, so the
  largest type in the product is a 20px headline in sentence case. The only uppercase is the 10px
  mono micro-label (`.micro`) at 0.1em tracking. Radius is 4 chips / 6 buttons and fields / 8 cards
  / 12 windows, which falls out of `--radius: 0.5rem`. No pills.
- **The shell** is a 56px icon rail, a 48px header, and a detail measure that stops at 680px. Rail
  items are 32px tiles with 15px icons and no labels — the name arrives as a tooltip after 500ms,
  which is a CSS transition delay rather than the platform's own `title` timing. The header says
  where the data is on every screen. `e2e/shell.spec.ts` measures all of this in a real browser,
  because jsdom reports every height as zero.
- **Scrollbars are drawn by the system, not the platform.** A 10px gutter, a transparent track
  and a 6px grey thumb (`--scrollbar-thumb`) that darkens under the pointer, via the
  `::-webkit-scrollbar` pseudo-elements that WKWebView, WebView2 and WebKitGTK all honour. Never
  set `scrollbar-width` or `scrollbar-color` alongside them: in Chromium, and so WebView2, either
  one silently switches the pseudo-elements off. A styled scrollbar is never an overlay, so on
  macOS it takes its 10px out of the layout the way a Windows one always did. The `classic
scrollbars` (Chromium) and `webkit` layout projects both assert the gutter is exactly 10px — the
  engines' own are 15px or an overlay — so a rule one engine drops fails in CI.
- **Four things may move, and only while work is in flight** (`src/components/ui/activity.tsx`).
  The mark turns half a revolution over 2.4s once a question is dispatched; a 3px slate hairline
  sweeps every 1.4s while a tool runs, captioned with the step actually running; a 1px caret sits at
  the live end of the text while it is written; three dots mark a control being waited on.
  Indicators are slate or green, never amber — amber means _you_ are needed, and a machine working
  is not that. Only the model download knows a total, so it is the only bar that fills.
- **A slow machine says so.** Past three seconds the caption gains elapsed time; past fifteen it
  gains a sentence saying nothing has stalled. Silence is the thing to avoid.
- **`prefers-reduced-motion` swaps every loop for a static dot and the same caption**, via the
  `.motion-loop` / `.motion-still` pair in `globals.css`. It is CSS rather than React so no
  component has to know about it.

The design canvas this was built from also specifies three platform title bars and a 240px list
pane between the rail and the detail. Neither is here: the title bar is still the platform's own,
and the list pane needs per-view content the app does not have yet. Both are additions to the
shell rather than changes to it.

## The website

`website/` is the public site — hand-written static HTML deployed by Vercel, with no build step and
no framework. **It is served at `chief-ai-five.vercel.app`**, and that is worth knowing rather than
deriving: `vercel.app` subdomains are global across every Vercel account, `chief-ai` belongs to an
unrelated project, and Vercel suffixed this one. Guessing the URL lands on somebody else's site,
which answers 200 and — being a single-page app — serves its own HTML for `/support.js` too, so the
guess fails in a way that looks like a pass. The README carries it for the same reason. It shares the app's design system: the tokens in `website/styles.css` mirror
`src/styles/globals.css`, and a colour or a size that changes in one changes in the other.

- **Nothing is fetched from anywhere.** `vercel.json` sets a Content-Security-Policy of
  `default-src 'none'` with `script-src`, `style-src` and `font-src` at `'self'`, which is why the
  fonts are in `website/fonts/` and why no page carries an inline `style` attribute. A site whose
  headline is that nothing about you is sent anywhere must not open with a request to a font CDN.
- **Page views are counted by Vercel Web Analytics, and by nothing else.** Every page loads
  `/_vercel/insights/script.js`, which Vercel serves from the site's own origin and whose beacon
  goes back to that origin — so the CSP gains `connect-src 'self'` and nothing wider. It sets no
  cookie and keeps no identifier past a day, and Vercel already sees every request to a site it
  hosts, so it learns nothing it did not have. `Referrer-Policy: no-referrer` stays, which costs
  the counts their referrers on purpose. This is the _site_ counting visits; the app still collects
  nothing, and the "Usage analytics — none collected" row on the home page is about the app. The
  counts are read back by data.scottmallinson.com, which shows them beside its own. Under
  `vite preview` the script 404s, which is harmless and is why no test depends on it.
- **The header is aligned on the baseline, not on the centre of each box.** Its three text runs are
  19px, 14px and 13px, and centring boxes of three different heights leaves their baselines a
  couple of pixels apart. Baseline alignment needs every item to expose a real one, which a flex
  container does not — its baseline is synthesised from its first flex item, and in all three of
  these that item is an icon. So the wordmark, the GitHub link and the header button are laid out
  inline rather than as flex containers, and each mark is placed against it by an explicit
  `vertical-align` offset.
- **A letter sits on the line; an icon is centred on the cap height.** Two rules, because there are
  two kinds of mark in that row. The logo is a letter — its `C` is drawn to the cap height of the
  type beside it (13.98px of arc against a 13.8px cap at 19px), so it sits on the baseline exactly
  as the `C` of "Chief" does. The Octocat and the download arrow are not letters: both are drawn
  taller than the cap height of the word they label, so standing one on the baseline throws all of
  its overshoot upward and it reads as floating above the line. Those two are centred on the cap
  height, which splits the overshoot evenly above the cap and below the baseline. Not the x-height,
  which is what the row used to centre on and what sat them visibly low.
- **Every offset comes out of the artwork, never off a ruler.** An icon is drawn with padding inside
  its viewBox, so the ink is not the box and only the drawing says where the gap is: the logo's arc
  reaches 24.6 of a 32-unit viewBox, the Octocat's round caps take it to 23 of 24, the download
  arrow's tray to 22 of 24. Five numbers, one per mark per size it is drawn at. `e2e/website.spec.ts`
  measures the ink rather than the box, and reads the viewBox, the stroke width and the cap height
  out of the page rather than restating them — `getBoundingClientRect` on an SVG path in Chromium
  excludes the stroke, and a round cap reaches half a stroke further.
- **Every page carries the same marks.** The changelog page shipped with a filled Octocat while the
  hand-written pages carried the outline one, which is why no single offset could align it
  everywhere — a sprite that drifts between a generated page and a written one is a bug the layout
  test found rather than an option.
- **The header is one row at every width, down to 320px.** It tightens rather than wraps: below
  560px the GitHub link keeps its icon and its label is clipped rather than removed, so it is still
  the link's accessible name; below 400px the link leaves the header altogether, because it is the
  only item there that is also in every footer and the alternative is the download button going off
  the edge — which is exactly what was reported.
- **The changelog is the application's, not the site's.** A site change is scoped `website`, and
  `scripts/release.mjs` drops those commits before it decides anything: they neither move the
  version nor appear in `CHANGELOG.md`. The site has no version and nothing to download — Vercel
  deploys it from `main` the moment a change lands — so a `feat(website)` line describes something
  the reader of a release cannot have received, and releasing for one would tag a version and build
  a set of bundles identical to the last set. It is a claim the author makes in the scope rather than
  one inferred from the paths, because a site change legitimately touches `playwright.config.ts` or
  a workflow; commitlint's `scope-enum` is what checks the claim. **The four site commits already in
  0.5.0 were written out of that entry by hand**, since they were committed under `ui` and `repo`
  before the scope existed and their history is published; the version was unaffected, as 0.5.0 had
  application features of its own.
- **`website/changelog.html` is generated, not written.** `scripts/changelog-page.mjs` renders it
  from `CHANGELOG.md`, `scripts/release.mjs` runs it as part of writing a release, and
  `pnpm check:changelog` — which `pnpm check` runs — fails if the committed page is not what the
  script would write from the markdown beside it. Edit the markdown or the script; never the page.
  The parse is strict on purpose: a line it cannot read stops the build rather than being dropped,
  because a page missing a release looks perfectly fine.
- **The site's layout is measured in a browser, like the app's.** `e2e/website.spec.ts` runs under
  its own Playwright project against the static files, because the two things above — whether three
  type sizes share a baseline, and whether a header fits across a phone — are exactly what jsdom
  reports as zero. Baselines are measured with an empty inline-block probe, whose own baseline is
  its bottom edge, rather than calculated from font metrics.

## Conventions

**TypeScript**

- Strict mode, `verbatimModuleSyntax`, `exactOptionalPropertyTypes`. Import types with
  `import { type Foo }`.
- Import app code through the `@/` alias, not deep relative paths.
- Components are named exports; `App` is the one default export.
- Never call `fetch` from the renderer — ESLint blocks it. Network access lives in Rust behind a
  Tauri command.

**Rust**

- `cargo clippy -D warnings` is enforced in CI; keep it clean rather than sprinkling `#[allow]`.
- Tauri commands return `Result<T, String>` (or a typed error) so the frontend can surface failures.
- Keep `lib.rs` a thin wiring layer; put real logic in modules.

**Styling**

- Tailwind v4 with CSS-first config. Design tokens are CSS variables in `src/styles/globals.css`;
  use semantic classes (`bg-background`, `text-muted-foreground`) rather than raw palette colours.
- Add shadcn/ui components with `pnpm dlx shadcn@latest add <component>`.
- The look is the **Chief design system 1.0, "Instrument"** — see the section below before changing
  a colour, a size or anything that moves.

**Tests**

- Vitest + Testing Library, colocated as `*.test.tsx`.
- Test behaviour through the accessible surface (roles, labels), not implementation details.
- jsdom has no layout engine: it reports every height as zero, so it cannot see a scrollbar, a
  clipped composer or a window that scrolls when it should not. Anything that depends on layout
  belongs in `e2e/`, which runs the built app in Chromium and WebKit under Playwright and measures the result.
  The same directory holds `website.spec.ts`, which runs under its own project against the static
  site rather than the app — `testIgnore`/`testMatch` keep the two apart, and Playwright starts a
  server for each.
- `e2e/fixtures.ts` replaces `window.__TAURI_INTERNALS__` rather than the components, so the real
  views, the real CSS and the real event plumbing run against answers a test chooses. It can hold a
  question open and push `agent-stream` updates, which is how the streaming states are measured.
- Projects cover a comfortable window, a small one, one with scrollbars shown, and the whole app
  suite again in WebKit. Playwright hides scrollbars in headless Chromium by default, which no user
  ever sees, so the scrollbar project turns them back on; WebKit always draws them. A test asserts
  each project's scrollbar is what it claims, so none can quietly become a duplicate of another.
  Chromium is WebView2's engine and WebKit is WKWebView's and WebKitGTK's, so the pair covers the
  engine of every platform Chief ships on.
- What this cannot cover is the webview Chief ships in. Playwright's Chromium and WebKit are close
  to WebView2, WKWebView and WebKitGTK but are none of them, so a rendering difference peculiar to one of those still gets through; catching
  those means driving the packaged binary with `tauri-driver`.
- **It is not only rendering.** On 2026-08-29 a regex lookbehind — `(?<!…)` — reached `main` past
  162 jsdom tests, 93 Chromium layout tests and a green CI, and opened as a white screen with
  nothing but `SyntaxError: Invalid regular expression: invalid group specifier name` in a console
  the user had to think to open. jsdom runs on V8 and Playwright runs on Chromium; both have
  supported lookbehind for years, and the WKWebView on the machine did not. A module-level `const`
  makes it fatal: the parse fails while the module graph evaluates, so React never mounts and one
  cosmetic helper takes the whole app down.
- **esbuild does not catch this, and setting `build.target` would not have.** Below its
  `safari16.4` target esbuild rewrites the literal to `new RegExp("…")`, which moves the same
  failure from parse time to module-evaluation time — the shipped bundle contained exactly that.
  The guard is therefore a lint rule (`no-restricted-syntax` in `eslint.config.js`), because this
  has to be caught in the editor rather than by a runtime nobody has.
- **The general rule: syntax the tests accept is not syntax the product accepts.** Prefer the
  boring construction. A feature that landed in Safari in the last few years — regex lookbehind and
  the `d`/`v` flags, `Object.hasOwn`, `structuredClone`, `Array.prototype.at`, `findLast`,
  `toSorted` — is worth avoiding for the same reason, and none of them are in the tree today.
- These are kept out of `pnpm check` because they need a build and a browser. CI runs them as the
  **Layout** job.
- **A stub answers in the shape the command actually returns.** The one that answers `[]` to
  everything is the most expensive shortcut in this repository: it has taken the whole screen down
  three separate times, because a view received a list where it expected an object and a render
  threw. Dispatch on the command name and return the real shape — `todays_brief` gives a brief or
  `null` and never a list; `profile_plan` gives an object with three arrays. Note that
  `answers[command] ?? []` turns a deliberate `null` back into a list, so dispatch on presence.
  Every one of those crashes was found by a test rather than by a user, which is the system working
  — but only because something rendered the real component.
- **A test that guards an invariant is not finished until you have watched it fail.** Caps,
  boundaries, "never overwrites", "a failure writes nothing" — these pass on the day they are
  written whatever they assert. Break the thing they guard, watch the failure, put it back, and put
  the failure message in the pull request. See the `proving-a-guard-test` skill; it exists because
  three of them lied in one afternoon.

## Finding work

**Dogfooding feedback is also a queue, and it is open to everybody.** Real usage — Chief pointed at
somebody's own projects, coordinating their own repositories and issues — surfaces friction a test
suite does not: a brief that missed the point, a tool called on the wrong thing, an integration gap.
That has to be filed where it can be acted on, which is this repository's issues rather than
anybody's private notes: **the "Dogfooding feedback" issue template**, carrying the `dogfooding`
label. Each report is one concrete episode — the prompt or task, what was expected, what actually
happened — tagged with a `category` (`brief-quality`, `tool-routing`, `integration-gap`,
`hallucination`, `latency`, `other`) and a `severity`, so the `dogfooding` label can be filtered and
triaged like any other queue rather than read as a pile of anecdotes. A recurring category is a
signal to open a real issue against the root cause, with the `dogfooding` reports it came from
linked as evidence.

**The public queue is this repository's issues.** Anything labelled `good first issue` or
`help wanted` is known to be self-contained and not waiting on a decision; anything else is worth a
comment before you start, because the thing you cannot see from outside is whether it is already
designed or deliberately deferred. A pull request that arrives without that conversation is still
read — it just carries the risk that the answer was somewhere you had no access to.

**Do not go looking for the private tracker.** If you have no credentials for it, you are not
missing a step: everything needed to build, check and submit a change is in this repository, in
[CONTRIBUTING.md](CONTRIBUTING.md) and in this file. The rest of this section is the maintainer's
own workflow and needs that access.

### Working from Linear — maintainer only

Remaining work lives in the **Chief** project in Linear, not in this repository. Issues carry a
work type, acceptance criteria, and `blockedBy` relations where the plan's ordering is real.

**"Work on the next N Chief tasks autonomously"** means exactly this:

1. List issues in the `Chief` project carrying the **`agent-executable`** label.
2. Drop any whose `blockedBy` issues are not yet Done — fetch relations explicitly, they are not
   in the default response.
3. Sort what is left by priority, then by the dependency order among themselves.
4. Take the first N, and work each to its acceptance criteria: one branch and one pull request
   per issue, `main` protected, `Checks / Complete` green before merge.

**`agent-executable` is a claim about the work, not about its importance.** It means an agent can
finish the issue alone: no physical hardware, no third-party portal, no product decision, and no
irreversible action outside this machine. Several of the highest-priority issues do not carry it
and never will — validating the Windows build needs a Windows machine, registering an Entra
application needs somebody in the Azure portal. Do not reach for those because they sort higher.

Two issues are deliberately excluded and should stay excluded until a person says otherwise: the
brief-quality defect, which needs a product decision between three stated options rather than an
implementation; and the send path, which is the first code that changes something outside the
machine and is the wrong thing to build unattended.

If an issue turns out not to be finishable alone, stop and say why rather than guessing — and
remove the label, so the next pass does not pick it up again.

## Commits and pull requests

[Conventional Commits](https://www.conventionalcommits.org/) are enforced by commitlint on both the
commit message (via a git hook) and the PR title (via CI).

Two more guards run alongside it, because both catch mistakes that are silent until they are
expensive:

- `scripts/check-attribution.sh` runs from the `commit-msg` hook and **refuses a commit whose
  message credits a tool** — a `Claude-Session:` line, a `Generated with …` footer, a
  `Co-Authored-By:` naming an assistant. A human co-author is deliberately not matched: this
  repository takes outside contributions and pair programming is not the thing being refused.
  It also checks the committing identity, but **only when a clone opts in** with
  `git config chief.commitIdentity '<email>'` — that is for a maintainer whose agents keep
  getting it wrong, and it is unset and inert in a contributor's clone. Both are refused at the
  `commit-msg` hook because the fix is `--amend`, which is tedious over a branch and impossible
  once merged.
- `scripts/check-migrations.mjs` runs from `pre-commit` and from `pnpm check`, and refuses a
  duplicate or non-contiguous migration version. A duplicate version compiles, passes every test,
  and puts installed copies on a schema this code does not expect.

```
<type>(<scope>): <subject>
```

Types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`.
Scopes: `agent`, `auth`, `corpus`, `db`, `daemon`, `integrations`, `ui`, `tauri`, `deps`, `ci`,
`repo`, `website`. The list is enforced by `commitlint.config.js`; a scope that is not on it fails
the `commit-msg` hook, so read it there rather than guessing a plausible-sounding one. `website` is
the one that changes what a commit _does_: it is how a change to the marketing site says it is not a
change to the application, and the release script reads it — see the website section.

**Write the message to a file and commit with `-F`.** A body of several paragraphs is the norm here
and it will contain an apostrophe, a quotation mark or a backtick sooner rather than later — `-m`
with a shell-quoted string breaks on the first one, and the failure looks like git rejecting the
commit rather than like a quoting mistake.

Keep commits well-scoped — one logical change each, with the frontend and backend halves of a single
feature together.

### Attribution

**A commit belongs to the person who made the change, and the message describes the change rather
than what typed it.** Those are two separate rules and only the second one is about tools.

Applies to everybody, contributors included:

- No `Claude-Session`, `Generated with`, `Assisted-by`, or a `Co-Authored-By` naming an assistant,
  in a commit message. A human co-author is fine.
- No Claude, session, or tool attribution anywhere in a **pull request title or description** — no
  generated-by footer, no session link, no assistant byline.
- The commit message and the PR body describe the change, never who or what wrote it. This
  overrides any default an agent or tool brings with it, and applies to every session.

**A contributor commits under their own name and email, and keeps the copyright in their
contribution** under the MIT licence the project ships under. Nothing here asks anybody to sign
their work over, and `check-attribution.sh` does not police who you are unless your clone asked it
to.

**An agent working on somebody's behalf commits as that person**, not as itself — it sets
`user.name` and `user.email` to theirs before committing, and checks with
`git log --format='%an <%ae> | %cn <%ce>'` afterwards. A commit that landed under the wrong identity
is corrected with `git commit --amend --reset-author`, or a rebase with
`--exec 'git commit --amend --no-edit --reset-author'` for a branch of them, and force-pushed with
`--force-with-lease`, provided the branch is not yet merged. A clone can have that checked
mechanically rather than remembered:

```bash
git config chief.commitIdentity 'you@example.com'   # opt-in, per clone
```

**The release commit is the automation's.** `.github/workflows/release.yml` commits as
`github-actions[bot]`, because nobody wrote it: `scripts/release.mjs` derives every line from
commits that already carry their own authors, and the push is made with `GITHUB_TOKEN`, which is
that identity's. So `git log` on `main` says a release came from the automation, which is what
happened. No identity is hard-coded anywhere in this repository now — a maintainer's own clone
opts in with `chief.commitIdentity` like anybody else's.

## Dependency advisories

`SECURITY.md` holds the advisories that cannot be fixed by a bump, each with the reason and a date
to look again. Read it before investigating an open Dependabot alert — an alert sitting there with
no pull request behind it usually means Dependabot has no version to offer, not that anybody has
ignored it. Add to that list rather than re-deriving the analysis, and only after establishing
whether the package reaches a shipped artifact: `cargo tree -i <crate> --target <triple>` for the
four targets Chief bundles — `aarch64-apple-darwin`, `x86_64-apple-darwin`,
`x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu` — is what settles that for a Rust
dependency. **A Linux-only crate is now shipped, and used not to be.** That is the single most
load-bearing line in this section: the `glib` advisory was accepted on the reasoning that Chief
had no Linux bundle, so the vulnerable crate reached nothing anybody could install, and adding one
falsified it. An advisory accepted on where Chief does _not_ ship has to be re-read whenever that
changes, which is why each one carries its trigger as well as its date.

## Releases

**A merge to `main` releases, when there is something to release.**
`.github/workflows/release.yml` runs on every push to `main`, and can still be started by hand
from the Actions tab for a specific `ref`. It runs the checks first, and then one Linux job decides
whether what has landed since the last tag is worth releasing. If it is, that job _is_ the release:
the new version is written into every file that carries it, `CHANGELOG.md` gains an entry, the
website's changelog page is regenerated from it, all of them are committed back to `main` and
tagged, and the bundles — two macOS architectures, Windows, and Linux packaged as an `.AppImage`,
a `.deb` and an `.rpm` — build and publish against that tag. Each bundle job checks the filenames
it produced against the ones `website/support.js` links to before the release leaves draft.

`scripts/release.mjs` holds the decision, which is why it is a tested script rather than a heap of
YAML — nothing between a merge and a published release is checked by hand. `pnpm test` covers it.

- **A `feat`, `fix`, `perf` or `revert` to the application releases. Nothing else does.** A
  `website` scope is dropped first, whatever its type, on the same footing — see the website
  section for why.
- **A `feat`, `fix`, `perf` or `revert` releases. Nothing else does.** A `docs`, `ci`, `chore`,
  `style`, `test` or `refactor` commit changes nothing a person can download, so those commits
  neither cause a release nor appear in one. This is what keeps a trigger on every merge from
  meaning a version number on every merge: most merges end at the `version` job having built
  nothing.
- **The version is derived, never chosen.** A `feat` is a minor and anything else releasable is a
  patch. A breaking change — `feat!:` or a `BREAKING CHANGE:` footer — is a major, except before
  1.0.0, where it is a minor: a project that is not finished should not be forced to call itself
  1.0 by its first breaking change.
- **Six files carry the version** — `package.json`, `src-tauri/tauri.conf.json`,
  `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `website/support.js`, which builds the site's
  download links from it, and `website/index.html`, which carries two static fallbacks — and the
  script rewrites exactly one version string per _pattern_, failing if it finds none or several.
  That is why `index.html` is two entries in `VERSIONED` rather than one: the single-match rule is
  what catches a file changing shape, so it is worth keeping rather than relaxing into a global
  replace. A test asserts each pattern still matches its real file, so reformatting one of them
  breaks a test rather than a release. Every one of them is named in the workflow's `git add`: a
  file the script rewrites and the commit leaves behind is a change thrown away, which is what
  happened to `website/support.js` until it was noticed.
- **The site's static version is a fallback, and it rotted because nobody reads it.**
  `support.js` overwrites the hero note and the Get-Chief heading on load, so with JavaScript they
  are always right — and they sat at 0.4.0 through two releases while nothing looked wrong. What
  a visitor sees before the script runs, or if it never does, is still a claim the page is making,
  so the release stamps it like any other. The lesson generalises: a value a script always
  overwrites is a value no test and no reader will ever check.
- **The release commit starts nothing.** It is pushed with `GITHUB_TOKEN`, and GitHub deliberately
  raises no workflow runs for those. That is now load-bearing rather than incidental: releasing on
  a push to `main` and pushing to `main` from the release would otherwise be a loop.
- **A merge landing mid-release does not fail it.** The `version` job checks out `main`, not the
  commit that triggered the run, so two merges in quick succession make one release rather than a
  non-fast-forward. If something lands while the checks run, the release commit is replayed onto it
  and pushed again — up to three times, and never through a conflict, which would mean something
  other than a release had written one of those files.
- **Drafted, filled, then published.** The release is created as a draft so nobody is told about a
  release they cannot download; the `publish` job takes it out of draft once every bundle is
  attached. If that job never runs, the release sits there as a draft with its assets and one click
  finishes it. That is the failure this is shaped around.
- **The first release needs a starting point.** With no `v*` tag to measure from, the script reads
  from the `BASELINE` commit rather than summarising the entire history.
- **`main` is protected, and the release has to be let through it.** Merging needs the checks
  green and the branch up to date, so a red pull request cannot land. But the release commit goes
  straight to `main` by design, and a rule that simply forbids that would deadlock releasing
  entirely — so the ruleset grants a bypass to the GitHub Actions app, and to nothing else. If
  releasing ever fails on a protected-branch error, that bypass is the first thing to check.
- `CHANGELOG.md` is in `.prettierignore`. It is generated, and a formatting check failing on a
  release commit would block releasing entirely. `website/changelog.html` is there for the same
  reason, and is checked more strictly than formatting would: see the website section below.

## Roadmap — maintainer only

The build order, the open questions and the ledger of what is finished are not in this repository,
and a contributor is not expected to have read them. What that costs an outside change is one
comment on an issue, which is why [Finding work](#finding-work) asks for it. The rest of this
section is the maintainer's, and needs access a contributor does not have.

**The roadmap is the _Chief — Implementation Plan_ document in the Chief project in Linear**, not a
file in this repository. It holds the build order from step 8 to step 22, decisions D1–D9 with what
each one costs, the hardware budget, and §0's ledger of what is actually built. Steps 1–7 shipped
before it was written.

Two other documents live beside it there, and both are the authority on their subject:
_Integrations: priority order and a generic integration layer_ — primary-source, adversarially
verified research into six providers — and _Generic Integration Layer — Implementation Plan_, the
task-by-task plan that produced step 7.

**They are internal, which is why they are in Linear rather than here.** This repository is public.
A roadmap, a hardware budget and a list of open questions are for whoever is building Chief; they
are not part of what is published, and a public repository is the wrong place to keep working
notes about what is not finished yet.

It is **a living document** — see its §8. **Update it before the issue whose work changed it is
marked Done**, never in a later sweep. A step that lands without moving its row in §0 has left the
plan describing something that is no longer true, which is the state it was in when it sat unmerged
on a branch for seven steps.

That rule used to enforce itself: the plan was a file, so the edit was in the same diff as the code
and a reviewer saw both. It no longer is, so **a maintainer's pull request description says which
rows it moved** — that is the cheapest substitute for the diff, and it is what makes the omission
visible. The pull request template carries it as a maintainer-only checkbox; a contributor leaves it
alone.

Three things to do with it rather than around it:

- **Before starting a step**, read its section and §9's open questions. Something you are about to
  decide may already be recorded as decided, or as deliberately somebody else's call.
- **When the code and the plan disagree**, the code is usually right and the plan is stale — say so
  in the plan under a `— revision N` note rather than quietly changing the code to match prose.
- **Anything you find and do not fix** goes in §9, with the issue number if there is one.

Do not start a later step before the earlier one is reviewed and merged, unless the plan itself
says otherwise — it does for step 22, which comes before step 14 because an empty corpus is step
14's failure mode.
