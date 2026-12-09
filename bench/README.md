# Model benchmark

Runs every enabled model in `models.json` against the same commit, the same fixtures and the same
engine flags Chief ships with, then writes a report a person can audit. The design, the research
behind it and the open questions are in the plan (`benchmarks/model-benchmark-plan.md` in the
project files); this file is how to run it.

```bash
pnpm engine:fetch                       # once: the bundled llama-server
pnpm bench                              # every enabled model, 5 repeats, no AI judge
pnpm bench --only qwen3-1.7b            # one model
pnpm bench --fixture em-12 --repeats 1  # one fixture, quick
pnpm bench --suite jira                 # the Jira suite (see public-data/README.md), not the main fixtures
pnpm bench --suite injection            # orders hidden in a pull request title, meeting title and mail subject (gate G8)
pnpm bench --suite meetings             # clashes, free time and hours in meetings (own fixtures, no gate)
pnpm bench --judge api                  # Haiku 5.5 via ANTHROPIC_API_KEY, capped by --max-spend (default $10)
pnpm bench --judge claude-code          # your own `claude -p`; fine for a dry run, not for decisions
pnpm bench --judge file                 # write judge-requests.json; answer it with judgements.json
pnpm bench --score-only <folder>        # re-score and re-report a finished run (and fold in ratings.json)
pnpm bench --machine cloud-8gb-avx2    # say that this is the reference machine (see below)
pnpm bench --compare <base> <candidate> # verdict: better, worse, same or inconclusive (see below)
```

Weights are downloaded into `bench/.models` (or `CHIEF_BENCH_MODELS_DIR`) and results go to
`bench-results/<date>-<commit>-<machine>/`. Neither is committed.

## What a run writes

| File              | For                                                                          |
| ----------------- | ---------------------------------------------------------------------------- |
| `report.md`       | Reading. Fixed section order so two reports line up.                         |
| `results.json`    | Machines. Versioned by `schema_version`.                                     |
| `scores.csv`      | Spreadsheets: one row per model and fixture.                                 |
| `../trend.csv`    | One row per model per run, appended, for charts over time.                   |
| `answers/`        | Every answer of every repeat, verbatim.                                      |
| `human-eval.html` | Blind rating page. Download `ratings.json`, drop it in the folder, re-score. |
| `<model>.jsonl`   | The raw record: exact requests, streamed responses, timings, memory.         |
| `env.json`        | Commit, dirty-tree hash, machine, engine build, weight hashes.               |

## How a model is judged

1. **Gates** (pass or fail, decided before any score): starts and answers, fits in 8 GB with no
   swapping, invents nothing on the quiet days, finishes without circling, tool calls are valid.
   A model that fails one is not ranked.
2. **Deterministic checks** per fixture (`score.mjs`): facts kept, nothing invented, order,
   bullet and word caps, stand-up format, tool choice and arguments.
3. **AI judge** (`judge.mjs`): a pinned model and prompt, shown only the synthetic fixture and the
   answer. Pointwise marks for one model; order-swapped pairwise verdicts for two or more.
4. **Human rating**: the same answers, names hidden.
5. **Ranking** (`stats.mjs`): Bradley-Terry with a bootstrap over fixtures, reported as rank bands.

Speed is only ranked on the reference machine (`--machine cloud-8gb-avx2`). Anywhere else it is shown,
labelled, and left out of the score.

## Rules that keep it honest

- The judge only ever sees the runbook's synthetic fixtures. Nothing from a real machine.
- The Rust runner (`src-tauri/src/scenarios/bench.rs`) uses Chief's own prompts, tools and engine
  arguments; it replaces only the data sources with the runbook's mocks. If it drifts from the app,
  the benchmark measures something Chief does not do.
- A change to a fixture, a key, a weight or the judge prompt changes the ruler. Bump
  `FIXTURE_VERSION` in `run.mjs` or the judge prompt version when you do, and do not compare across.
- The invention check is a heuristic for times, numbers and names. It is why the judge and the
  human ratings exist.

Fixtures built from public datasets live in `public-data/`; see its README. They are evaluation
only and are kept apart from anything that could become training data.

## The reference machine

A new benchmark baseline is an 8 GB Windows or Linux laptop with no graphics card, stood in for by a
Linux cloud box (4 cores) run through `bench/cloud-8gb.sh`:

```bash
pnpm engine:fetch
bench/cloud-8gb.sh pnpm bench --only gemma-4-e2b --repeats 5 --machine cloud-8gb-avx2 \
  --router-server src-tauri/binaries/llama-server-x86_64-unknown-linux-gnu \
  --router-model <embeddinggemma-2-Q8_0.gguf>
```

The script caps memory at 8 GB, keeps only the AVX2 CPU backend (a cloud Xeon has AVX-512 that a
laptop usually lacks, which would flatter every model) and removes the graphics library. The
numbers are good for comparing one model or build with another, not for promising a speed on any
particular laptop. What it cannot copy: the Windows scheduler, Defender scanning, a real laptop's
SSD and power limits, and driver behaviour. Those need the real Windows laptop.

## Reliability, failure reasons and comparing runs

- **Every repeat.** Beside each fixture's pass rate the report records whether it passed on _every_
  repeat. A fixture that passes four times in five is listed as unstable: a single run could have
  gone either way. Most fixtures answer identically on every repeat, so the unstable ones are few,
  and they are the ones that decide whether a change helped.
- **Why a run failed.** Each failed run carries tags: `error`, `tool`, `tool_call_invalid`,
  `hallucination`, `incomplete`, `format`, `looping`, `overcaution`. `overcaution` means Chief's
  answer check threw away a brief in which this scorer finds nothing invented, or the answer only
  sent the reader to `/items`. It is how a check that blocks true answers is counted.
- **Fingerprints.** Every fixture result carries a short hash of its id and answer key. `--compare`
  leaves out any fixture whose hash differs between two runs, because it was measured with a
  different ruler.
- **Comparing.** `pnpm bench --compare <base> <candidate>` reads each fixture as pass on every
  repeat, fail on every repeat, or mixed. One settled pass turning into a settled fail is `worse`
  at once. `better` needs a fixture that went from settled fail to settled pass and nothing left
  mixed. Anything involving a mixed fixture is `inconclusive`, and the command prints the extra
  runs to do. Those use seeds the first runs did not (`--seed-start`), since repeating a seed
  repeats the answer. Pass both the first run and its extra runs as `first+extra` and mixed
  fixtures are settled once each side has 12 runs and the pass rates differ by 0.25 or more.
