#!/usr/bin/env bash
# Reference benchmark machine: an 8 GB Windows or Linux laptop with no graphics
# card, approximated on a Linux cloud box. See "Where it runs" in the plan.
#
#   bench/cloud-8gb.sh pnpm bench --only gemma-4-e2b --repeats 5 \
#       --machine cloud-8gb-avx2 --router-server <server> --router-model <gguf>
#
# What it does, and why:
#   * puts the command in a memory cgroup capped at 8 GB, so a model that would
#     swap on the real machine is killed here instead of quietly using the rest;
#   * keeps only the AVX2 (Haswell) CPU backend in the engine's lib directory.
#     The engine picks the newest instruction set the CPU has at run time, and a
#     cloud Xeon has AVX-512 that a typical laptop lacks, which would flatter
#     every model. Delete src-tauri/binaries/lib and run `pnpm engine:fetch` to undo;
#   * removes the Vulkan library and sets CHIEF_ENGINE_GPU=off, matching Chief's
#     CPU-by-default on Windows and Linux;
#   * puts exactly one directory on LD_LIBRARY_PATH (the loader-path bug with
#     several entries is a known, separate problem).
# Needs root for the cgroup (cgroup v1 memory controller; the common cloud case).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LIB="$ROOT/src-tauri/binaries/lib"
CAP_BYTES="${CHIEF_BENCH_MEMORY_CAP_BYTES:-8589934592}"

[ -d "$LIB" ] || { echo "run 'pnpm engine:fetch' first" >&2; exit 1; }
for f in "$LIB"/libggml-cpu-*.so; do
  [ "$(basename "$f")" = libggml-cpu-haswell.so ] || rm -f "$f"
done
rm -f "$LIB/libggml-vulkan.so"

CG=/sys/fs/cgroup/memory/chief-bench
if [ -d /sys/fs/cgroup/memory ]; then
  mkdir -p "$CG"
  echo "$CAP_BYTES" > "$CG/memory.limit_in_bytes"
  echo 0 > "$CG/memory.max_usage_in_bytes"
  echo $$ > "$CG/cgroup.procs"
else
  echo "no cgroup v1 memory controller: running WITHOUT the 8 GB cap" >&2
fi

export CHIEF_ENGINE_GPU=off
export LD_LIBRARY_PATH="$LIB"
exec "$@"
