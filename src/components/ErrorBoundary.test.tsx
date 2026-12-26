import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ErrorBoundary } from '@/components/ErrorBoundary';

let broken = true;

function Fragile() {
  if (broken) throw new Error('markdown is undefined');

  return <p>All well</p>;
}

describe('ErrorBoundary', () => {
  beforeEach(() => {
    broken = true;
    // React reports every caught error here, which is noise in a test about it.
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('says what went wrong and leaves the rest of the screen alone', () => {
    render(
      <>
        <p>The rest</p>
        <ErrorBoundary>
          <Fragile />
        </ErrorBoundary>
      </>,
    );

    expect(screen.getByRole('alert')).toHaveTextContent('markdown is undefined');
    expect(screen.getByText('The rest')).toBeInTheDocument();
  });

  it('draws it again when asked, once whatever broke it has passed', async () => {
    render(
      <ErrorBoundary>
        <Fragile />
      </ErrorBoundary>,
    );
    broken = false;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));

    expect(screen.getByText('All well')).toBeInTheDocument();
  });
});
