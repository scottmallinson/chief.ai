import { Github } from '@/components/icons/brand';
import { Integration } from '@/components/settings/Integration';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { GITHUB } from '@/lib/integrations';

/** GitHub, signed in to with a device code. */
export function GitHub({ integrations }: { integrations: UseIntegrations }) {
  return (
    <Integration
      integrations={integrations}
      service={GITHUB}
      title="GitHub"
      description="Lets Chief read your pull requests. Sign-in happens in your browser and the token is stored only on this machine."
      connectLabel="Connect GitHub"
      addLabel="Add another GitHub account"
      icon={<Github aria-hidden />}
      grants={
        <>
          Chief asks for the <span className="font-mono text-[12px]">repo</span> scope, which is
          read <strong>and write</strong> across your public and private repositories. That is
          broader than it needs: GitHub offers OAuth apps no read-only scope for private
          repositories. Chief only reads.
        </>
      }
      registrationHelp={
        <>
          Make an <strong>OAuth app</strong> on GitHub under Settings → Developer settings, tick{' '}
          <strong>Enable Device Flow</strong>, and paste its client id. It is not a secret — Chief
          never needs the client secret, because the device flow has none.
        </>
      }
    />
  );
}
