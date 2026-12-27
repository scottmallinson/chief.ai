import { Calendars } from '@/components/settings/Calendars';
import { Corpus } from '@/components/settings/Corpus';
import { GitHub } from '@/components/settings/GitHub';
import { Jira } from '@/components/settings/Jira';
import { Linear } from '@/components/settings/Linear';
import { LocalData } from '@/components/settings/LocalData';
import { LocalModel } from '@/components/settings/LocalModel';
import { Outlook } from '@/components/settings/Outlook';
import { Profile } from '@/components/settings/Profile';
import { ThisMachine } from '@/components/settings/ThisMachine';
import { WhenClosed } from '@/components/settings/WhenClosed';
import { useIntegrations } from '@/hooks/use-integrations';

/**
 * Configuration surface for the model, integrations and local data.
 *
 * Only the order of the cards is decided here. Each card is a file of its own in
 * `components/settings`.
 */
export function SettingsView() {
  // **Read once, here.** Every card below is handed this rather than calling
  // the hook itself, so the connections are read once per screen and every
  // card is looking at the same answer — connect or disconnect in one and the
  // rest move with it, without a reload.
  const integrations = useIntegrations();

  return (
    <div className="h-full overflow-y-auto">
      <div className="px-7 py-6">
        <div className="flex max-w-[680px] flex-col gap-3">
          <LocalModel />
          <Corpus />
          <Profile />
          <ThisMachine />
          <WhenClosed />
          <Calendars integrations={integrations} />
          <Linear integrations={integrations} />
          <GitHub integrations={integrations} />
          <Outlook integrations={integrations} />
          <Jira integrations={integrations} />
          <LocalData />
        </div>
      </div>
    </div>
  );
}
