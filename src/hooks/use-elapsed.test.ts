import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useElapsed } from './use-elapsed';

describe('useElapsed', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('counts whole seconds while running', () => {
    const { result } = renderHook(() => useElapsed(true));

    act(() => {
      vi.advanceTimersByTime(4000);
    });

    expect(result.current).toBe(4);
  });

  it('goes back to zero when the wait ends, and starts again from zero', () => {
    const { result, rerender } = renderHook(({ running }) => useElapsed(running), {
      initialProps: { running: true },
    });

    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current).toBe(5);

    rerender({ running: false });
    expect(result.current).toBe(0);

    rerender({ running: true });
    expect(result.current).toBe(0);
  });
});
