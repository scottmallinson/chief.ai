import { Mail } from 'lucide-react';

import { Integration } from '@/components/settings/Integration';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { MICROSOFT } from '@/lib/integrations';

/** Outlook mail and calendar, signed in to through the browser. */
export function Outlook({ integrations }: { integrations: UseIntegrations }) {
  return (
    <Integration
      integrations={integrations}
      service={MICROSOFT}
      title="Outlook"
      description="Lets Chief read your mail and calendar. Sign-in opens your browser and comes back to a port on this machine; the token is stored only here."
      connectLabel="Connect Outlook"
      addLabel="Add another Outlook account"
      icon={<Mail aria-hidden />}
      registrationHelp={
        <>
          Register an <strong>application</strong> in Entra, add a{' '}
          <strong>Mobile and desktop</strong> redirect of{' '}
          <span className="font-mono text-[12px]">http://localhost</span>, and paste its application
          (client) id. It is not a secret — Chief signs in as a public client, which has none.
        </>
      }
    />
  );
}
