import { Component, type ReactNode } from 'react';

import { Button } from '@/components/ui/button';

interface Props {
  children: ReactNode;
}

interface State {
  problem: string | null;
}

/**
 * What is shown in place of something that could not be drawn.
 *
 * React takes the whole window down when a component throws while rendering,
 * and what is left is a blank page with the reason in a console nobody opens.
 * One of these around each part of the screen keeps the rest of it working,
 * and one around everything means there is always something to read.
 *
 * A class because React has no hook for this.
 */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { problem: null };

  static getDerivedStateFromError(cause: unknown): State {
    return { problem: cause instanceof Error ? cause.message : String(cause) };
  }

  override render() {
    if (this.state.problem === null) return this.props.children;

    return (
      <div className="flex h-full items-center justify-center p-6" role="alert">
        <div className="max-w-[420px] rounded-lg border border-border p-6">
          <h2 className="text-base font-semibold tracking-[-0.015em]">
            This part of Chief could not be shown
          </h2>
          <p className="mt-1.5 text-sm text-muted-foreground">
            Nothing you have saved is affected. Try again, or reload the window if it keeps
            happening.
          </p>
          <p className="mt-3 font-mono text-xs break-words text-muted-foreground" data-selectable>
            {this.state.problem}
          </p>
          <div className="mt-4 flex gap-2">
            <Button size="sm" onClick={() => this.setState({ problem: null })}>
              Try again
            </Button>
            <Button size="sm" variant="outline" onClick={() => window.location.reload()}>
              Reload
            </Button>
          </div>
        </div>
      </div>
    );
  }
}
