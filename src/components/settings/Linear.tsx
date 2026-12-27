import { LinearKey } from '@/components/LinearKey';
import { SettingsSection } from '@/components/settings/SettingsSection';
import { Chip } from '@/components/ui/chip';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { LINEAR } from '@/lib/integrations';

/**
 * Linear, connected with a pasted key.
 *
 * Its own card for the same reason the calendar has one: there is no sign-in
 * flow, so an `Integration` would be a browser round trip that never happens.
 */
export function Linear({ integrations }: { integrations: UseIntegrations }) {
  const { accountsFor, reload, status } = integrations;
  const workspaces = accountsFor(LINEAR);

  return (
    <SettingsSection
      title="Linear"
      description="What is assigned to you and not finished — the one thing pull requests and mail cannot tell Chief, because they are the outputs of work rather than the record of it."
      state={
        // As the calendar card, and for the same reason.
        status === 'loading' ? (
          <Chip tone="quiet">Checking</Chip>
        ) : workspaces.length > 0 ? (
          <Chip tone="verified" dot>
            {workspaces.length === 1 ? '1 workspace' : `${workspaces.length} workspaces`}
          </Chip>
        ) : (
          <Chip tone="quiet">Not connected</Chip>
        )
      }
    >
      <LinearKey accounts={workspaces} onChanged={reload} />
    </SettingsSection>
  );
}
