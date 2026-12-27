import { CalendarSubscriptions } from '@/components/CalendarSubscriptions';
import { SettingsSection } from '@/components/settings/SettingsSection';
import { Chip } from '@/components/ui/chip';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { CALENDAR } from '@/lib/integrations';

/**
 * Calendars subscribed to by address.
 *
 * Its own card rather than a third `Integration`: there is no sign-in, no
 * account to name at the provider and nothing to disconnect from — which is
 * the entire reason it works where Outlook does not.
 */
export function Calendars({ integrations }: { integrations: UseIntegrations }) {
  const { accountsFor, reload, status } = integrations;
  const subscriptions = accountsFor(CALENDAR);

  return (
    <SettingsSection
      title="Calendar subscriptions"
      description="Any calendar that publishes an address — Google, Outlook, iCloud, Fastmail. Nothing to register and nobody to ask, and Chief reads it straight from the provider."
      state={
        // "Checking" until it has been, like every `Integration` card. Reading
        // the count alone said "None" on the first frame, before the
        // connections had been read at all — a card asserting something it had
        // not yet looked up, and the reason a test had to wait for the count
        // rather than assert it.
        status === 'loading' ? (
          <Chip tone="quiet">Checking</Chip>
        ) : subscriptions.length > 0 ? (
          <Chip tone="verified" dot>
            {subscriptions.length === 1 ? '1 calendar' : `${subscriptions.length} calendars`}
          </Chip>
        ) : (
          <Chip tone="quiet">None</Chip>
        )
      }
    >
      <CalendarSubscriptions accounts={subscriptions} onChanged={reload} />
    </SettingsSection>
  );
}
