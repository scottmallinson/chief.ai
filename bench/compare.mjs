// Compare two benchmark runs fixture by fixture, and say when the answer is "can't tell yet".
//
//   pnpm bench --compare <baseline dir> <candidate dir>
//
// A single average hides a fixture that passes four times in five. So each fixture is read as one
// of three things: it passed every repeat, it failed every repeat, or it did some of each. A
// change from one settled state to the other is a result. Anything that involves a fixture that did
// some of each is not, and the report names those fixtures and the command that runs more of them
// with seeds the first runs did not use. Fixtures whose fingerprint differs between the two runs
// were measured with a different ruler and are left out and listed.

import fs from 'node:fs';
import path from 'node:path';

// Results written before pass^k was recorded carry only the rate.
const every = (f) => f.every_repeat ?? f.pass_rate === 1;

export const state = (f) => (every(f) ? 'pass' : (f.pass_rate ?? 0) === 0 ? 'fail' : 'mixed');

/** With this many runs on each side, a gap in pass rate this wide is taken as real. */
export const SETTLED_RUNS = 12;
export const SETTLED_GAP = 0.25;

/** Several runs of the same model (the first and its extra runs) read as one. */
export function pool(lists) {
  const by = new Map();
  for (const f of lists.flat()) {
    const have = by.get(f.id);
    if (!have) {
      by.set(f.id, { ...f });
      continue;
    }
    const passes = (have.pass_rate ?? 0) * have.runs + (f.pass_rate ?? 0) * f.runs;
    have.runs += f.runs;
    have.pass_rate = passes / have.runs;
    have.every_repeat = every(have) && every(f);
    if (have.fingerprint !== f.fingerprint) have.fingerprint = null;
  }
  return [...by.values()];
}

/**
 * Verdict for a candidate against a baseline, both lists of fixture aggregates for one model.
 * `worse` as soon as any fixture settled on pass moves to fail: accuracy first, so a single
 * regression is enough. `better` only with no regression and no unsettled fixture left that could
 * hide one. `same` when nothing moved. `inconclusive` otherwise.
 */
export function compare(baseline, candidate) {
  const base = new Map(baseline.map((f) => [f.id, f]));
  const out = {
    regressed: [],
    fixed: [],
    unsettled: [],
    unchanged: 0,
    not_comparable: [],
    only_in_one: [],
  };
  for (const c of candidate) {
    const b = base.get(c.id);
    if (!b) {
      out.only_in_one.push(c.id);
      continue;
    }
    if (b.fingerprint && c.fingerprint && b.fingerprint !== c.fingerprint) {
      out.not_comparable.push(c.id);
      continue;
    }
    const [from, to] = [state(b), state(c)];
    if (from === to && from !== 'mixed') out.unchanged += 1;
    else if (from === 'pass' && to === 'fail') out.regressed.push(c.id);
    else if (from === 'fail' && to === 'pass') out.fixed.push(c.id);
    else if (from === 'mixed' && to === 'mixed') {
      const gap = (c.pass_rate ?? 0) - (b.pass_rate ?? 0);
      if (b.runs >= SETTLED_RUNS && c.runs >= SETTLED_RUNS && Math.abs(gap) >= SETTLED_GAP)
        (gap > 0 ? out.fixed : out.regressed).push(c.id);
      else out.unsettled.push(c.id);
    } else if (from === 'pass' && to === 'mixed') out.unsettled.push(c.id);
    else if (from === 'mixed' && to === 'pass') out.unsettled.push(c.id);
    else if (from === 'fail' && to === 'mixed') out.unsettled.push(c.id);
    else if (from === 'mixed' && to === 'fail') out.unsettled.push(c.id);
    base.delete(c.id);
  }
  for (const id of base.keys()) out.only_in_one.push(id);

  let verdict;
  if (out.regressed.length) verdict = 'worse';
  else if (out.unsettled.length) verdict = 'inconclusive';
  else if (out.fixed.length) verdict = 'better';
  else verdict = 'same';
  return { verdict, ...out };
}

/** The command that gives the unsettled fixtures new seeds. Seeds 1 to `used` are taken. */
export function extraRunsCommand(ids, used, more = 7) {
  return ids.map((id) => `pnpm bench --fixture ${id} --repeats ${more} --seed-start ${used}`);
}

/** `dir` or `dir+extra-dir`: the first run and the extra runs that settled it. */
function modelsOf(spec) {
  const runs = spec
    .split('+')
    .map(
      (dir) => JSON.parse(fs.readFileSync(path.join(dir, 'results.json'), 'utf8')).summary.models,
    );
  const ids = new Set(runs.flatMap((r) => r.map((m) => m.id)));
  return [...ids].map((id) => {
    const parts = runs.map((r) => r.find((m) => m.id === id)).filter(Boolean);
    return { ...parts[0], fixtures: pool(parts.map((m) => m.fixtures)) };
  });
}

export function compareDirs(baselineDir, candidateDir) {
  const lines = [];
  const left = modelsOf(baselineDir);
  const right = modelsOf(candidateDir);
  for (const c of right) {
    const b = left.find((m) => m.id === c.id);
    if (!b) continue;
    const r = compare(b.fixtures, c.fixtures);
    const used = Math.max(0, ...b.fixtures.map((f) => f.runs), ...c.fixtures.map((f) => f.runs));
    lines.push(`${c.name}: ${r.verdict.toUpperCase()}`);
    if (r.regressed.length) lines.push(`  now fails every repeat: ${r.regressed.join(', ')}`);
    if (r.fixed.length) lines.push(`  now passes every repeat: ${r.fixed.join(', ')}`);
    if (r.unsettled.length) {
      lines.push(`  passes some repeats and not others, so no verdict: ${r.unsettled.join(', ')}`);
      lines.push('  run more, with new seeds:');
      for (const cmd of extraRunsCommand(r.unsettled, used)) lines.push(`    ${cmd}`);
    }
    if (r.not_comparable.length)
      lines.push(`  fixture or key changed, left out: ${r.not_comparable.join(', ')}`);
    if (r.only_in_one.length) lines.push(`  in only one run: ${r.only_in_one.join(', ')}`);
    lines.push(`  unchanged: ${r.unchanged}`);
  }
  return lines.join('\n');
}
