import type { ReactNode } from 'react';

interface SettingsSectionProps {
  title: string;
  description: string;
  /** The chip on the right: state, never an action. */
  state: ReactNode;
  children?: ReactNode;
}

export function SettingsSection({ title, description, state, children }: SettingsSectionProps) {
  return (
    <section className="rounded-lg border border-border bg-card p-4">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0 flex-1">
          <h2 className="text-base font-semibold tracking-[-0.015em]">{title}</h2>
          <p className="mt-1 text-sm leading-relaxed text-muted-foreground">{description}</p>
        </div>
        <span className="shrink-0">{state}</span>
      </div>
      {children}
    </section>
  );
}
