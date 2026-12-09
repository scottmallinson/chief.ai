import { describe, expect, it } from 'vitest';

import { compare, extraRunsCommand, pool, state } from './compare.mjs';

const fx = (id, rate, runs = 5, fingerprint = 'aaa') => ({
  id,
  runs,
  pass_rate: rate,
  every_repeat: rate === 1,
  fingerprint,
});

describe('state', () => {
  it('reads a fixture as pass, fail or mixed', () => {
    expect(state(fx('a', 1))).toBe('pass');
    expect(state(fx('a', 0))).toBe('fail');
    expect(state(fx('a', 0.8))).toBe('mixed');
  });
});

describe('compare', () => {
  it('is worse as soon as one settled pass becomes a settled fail', () => {
    const r = compare([fx('a', 1), fx('b', 1)], [fx('a', 0), fx('b', 1)]);
    expect(r.verdict).toBe('worse');
    expect(r.regressed).toEqual(['a']);
  });
  it('is better only when something was fixed and nothing is unsettled', () => {
    expect(compare([fx('a', 0)], [fx('a', 1)]).verdict).toBe('better');
    expect(compare([fx('a', 0), fx('b', 0.8)], [fx('a', 1), fx('b', 0.8)]).verdict).toBe(
      'inconclusive',
    );
  });
  it('will not call a fixture that sometimes passes either way', () => {
    const r = compare([fx('a', 0.8)], [fx('a', 1)]);
    expect(r.verdict).toBe('inconclusive');
    expect(r.unsettled).toEqual(['a']);
  });
  it('says same when nothing moved', () => {
    expect(compare([fx('a', 1), fx('b', 0)], [fx('a', 1), fx('b', 0)]).verdict).toBe('same');
  });
  it('leaves out a fixture whose ruler changed', () => {
    const r = compare([fx('a', 1, 5, 'old')], [fx('a', 0, 5, 'new')]);
    expect(r.verdict).toBe('same');
    expect(r.not_comparable).toEqual(['a']);
  });
  it('settles two mixed fixtures only with enough runs and a wide gap', () => {
    expect(compare([fx('a', 0.4, 5)], [fx('a', 0.9, 5)]).verdict).toBe('inconclusive');
    expect(compare([fx('a', 0.4, 14)], [fx('a', 0.9, 14)]).verdict).toBe('better');
    expect(compare([fx('a', 0.9, 14)], [fx('a', 0.4, 14)]).verdict).toBe('worse');
    expect(compare([fx('a', 0.5, 14)], [fx('a', 0.6, 14)]).verdict).toBe('inconclusive');
  });
});

describe('pool', () => {
  it('adds the extra runs to the first', () => {
    const [p] = pool([[fx('a', 0.8, 5)], [fx('a', 1, 7)]]);
    expect(p.runs).toBe(12);
    expect(p.pass_rate).toBeCloseTo(11 / 12);
    expect(p.every_repeat).toBe(false);
  });
});

describe('extraRunsCommand', () => {
  it('starts the seeds after the ones already used', () => {
    expect(extraRunsCommand(['a'], 5)).toEqual([
      'pnpm bench --fixture a --repeats 7 --seed-start 5',
    ]);
  });
});
