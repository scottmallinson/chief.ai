import { SquareKanban } from 'lucide-react';

import { AtlassianToken } from '@/components/AtlassianToken';
import { Integration } from '@/components/settings/Integration';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { ATLASSIAN } from '@/lib/integrations';

/** Jira and Confluence, signed in to through the browser or with a pasted token. */
export function Jira({ integrations }: { integrations: UseIntegrations }) {
  return (
    <Integration
      integrations={integrations}
      service={ATLASSIAN}
      title="Jira"
      description="Lets Chief read the Jira issues assigned to you and not finished, and — connected with a token — the Confluence pages you have been writing. Sign-in opens your browser and comes back to a port on this machine; the token is stored only here."
      connectLabel="Connect Atlassian"
      addLabel="Add another Atlassian account"
      icon={<SquareKanban aria-hidden />}
      grants={
        <>
          Chief asks for <strong>read-only</strong> scopes, and Atlassian enforces that at sign-in
          rather than taking Chief's word for it — this connection cannot create, edit or transition
          anything, and Chief would have to ask you to sign in again to gain that. It also registers
          itself with Atlassian when you connect, so there is no client id to paste and nothing
          about this copy of Chief is shared with anyone else's.
        </>
      }
      fallback={(onChanged) => <AtlassianToken onChanged={onChanged} />}
    />
  );
}
