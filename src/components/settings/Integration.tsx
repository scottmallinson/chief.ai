import type { ReactNode } from 'react';

import { ConnectedAccount } from '@/components/settings/ConnectedAccount';
import { SettingsSection } from '@/components/settings/SettingsSection';
import { SignInRegistration } from '@/components/SignInRegistration';
import { Dots } from '@/components/ui/activity';
import { Button } from '@/components/ui/button';
import { Chip } from '@/components/ui/chip';
import { useElapsed } from '@/hooks/use-elapsed';
import type { UseIntegrations } from '@/hooks/use-integrations';
import { useSyncState } from '@/hooks/use-sync-state';

/** m:ss. A code with fifteen minutes on it reads as a clock, not a number. */
function countdown(seconds: number): string {
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}

/** One provider's row: how it signs in, and which accounts are connected. */
interface IntegrationProps {
  /**
   * The screen's one reading of the connections.
   *
   * Passed in rather than read here. Every card calling `useIntegrations`
   * itself read the table once per card and kept its own copy of the answer,
   * so after an action they disagreed until whichever card owned the change
   * reloaded — and they settled at five different moments, which a test had
   * to `waitFor` around (REC-42).
   */
  integrations: UseIntegrations;
  /** The value stored in `integration_accounts.service`. */
  service: string;
  title: string;
  description: string;
  /** What the connect button says when nothing is connected yet. */
  connectLabel: string;
  /** What it says when adding a second account. */
  addLabel: string;
  icon: ReactNode;
  /**
   * Where the user makes a registration of their own, in a sentence.
   *
   * Optional, because not every provider has one to make. Atlassian registers
   * Chief at sign-in and the client belongs to that account, so there is no id
   * to paste and offering a field for one would be offering a setting that
   * does nothing.
   */
  registrationHelp?: ReactNode;
  /**
   * What connecting actually permits, said before the button rather than
   * after.
   *
   * Every provider Chief reads holds more than it needs — GitHub's `repo`
   * scope is read *and* write across private repositories — and burying that
   * is the omission this prop exists to prevent.
   */
  grants?: ReactNode;
  /**
   * A second way to connect, under the sign-in button.
   *
   * Only Atlassian has one, and only because its sign-in can be taken away by
   * somebody who is not the user: the MCP server is part of Rovo, so an
   * administrator switching that off ends the browser route entirely. Taking
   * the card's own `reload` means a connection made down there refreshes the
   * account list up here — `useIntegrations` is per-component state, so a
   * second copy of the hook would refresh a list nobody is looking at.
   */
  fallback?: (onChanged: () => void) => ReactNode;
}

/**
 * A connected service.
 *
 * Written once for every provider rather than per service: the hook already
 * takes the service by name, and the only thing that differed was the words.
 */
export function Integration({
  integrations,
  service,
  title,
  description,
  connectLabel,
  addLabel,
  icon,
  registrationHelp,
  grants,
  fallback,
}: IntegrationProps) {
  const {
    accountsFor,
    login,
    connecting,
    status,
    disconnecting,
    errorFor,
    noticeFor,
    connect,
    cancel,
    disconnect,
    rename,
    reload,
  } = integrations;

  const { states } = useSyncState();

  const accounts = accountsFor(service);
  // Asked for by name. One hook serves every card, so a flat `error` would
  // put GitHub's failure on the Outlook and Jira cards too.
  const error = errorFor(service);
  const notice = noticeFor(service);
  // Only the sign-in flow blocks, and only the sign-in button: a browser tab
  // the user has not come back from is no reason another account cannot be
  // renamed or removed.
  const signingIn = status === 'working' || status === 'awaiting-user';
  const prompt = login !== null && connecting === service ? login : null;

  // The user is the one being waited on here, and a device code does not last
  // forever, so the wait is stated as what is left of it rather than as an
  // indicator that could run all afternoon. A browser sign-in has no code and
  // no countdown of its own, so it is simply waited on.
  const waited = useElapsed(prompt !== null);
  const remaining = prompt?.kind === 'device' ? Math.max(0, prompt.expiresIn - waited) : 0;

  // Named once: the sign-in button says it, and the client id field points at
  // it by name, so the two cannot drift apart on screen.
  const signInLabel = accounts.length > 0 ? addLabel : connectLabel;

  return (
    <SettingsSection
      title={title}
      description={description}
      state={
        status === 'loading' ? (
          <Chip tone="quiet">Checking</Chip>
        ) : accounts.length === 0 ? (
          <Chip tone="quiet">Not connected</Chip>
        ) : (
          <Chip tone="verified" dot>
            {accounts.length === 1 ? 'Connected' : `${accounts.length} accounts`}
          </Chip>
        )
      }
    >
      {accounts.length > 0 && (
        <div className="mt-3">
          {accounts.map((account) => (
            <ConnectedAccount
              key={account.id}
              account={account}
              onRename={rename}
              onDisconnect={disconnect}
              leaving={disconnecting.includes(account.id)}
              sync={states.get(account.id)}
              onReconnect={() => connect(service, 'again')}
            />
          ))}
        </div>
      )}

      {prompt?.kind === 'device' && (
        <div className="mt-4 rounded-md border border-border p-4" role="status">
          {/* Chief opens the page with the code already in it, so this reads
              as confirmation rather than as an instruction. The code and the
              plain address stay on screen because the prefill is built from
              something GitHub does not document: if it stops working, this
              panel is still everything the user needs. */}
          <p className="text-sm">
            Your browser is open at{' '}
            <span className="font-mono text-[13px]" data-selectable>
              {prompt.verificationUri}
            </span>{' '}
            with this code filled in. Enter it yourself if it is not.
          </p>
          <p className="mt-2 font-mono text-xl tracking-[0.2em]" data-selectable>
            {prompt.userCode}
          </p>
          {remaining > 0 ? (
            <p className="mt-2.5 flex items-center gap-2 micro text-muted-foreground">
              <Dots />
              Waiting for you to finish in the browser · {countdown(remaining)} left
            </p>
          ) : (
            <p className="mt-2.5 micro text-attention-text">
              This code has expired. Start again to get another.
            </p>
          )}
          <div className="mt-3">
            <Button variant="outline" size="sm" onClick={cancel}>
              Cancel
            </Button>
          </div>
        </div>
      )}

      {prompt?.kind === 'browser' && (
        <div className="mt-4 rounded-md border border-border p-4" role="status">
          <p className="text-sm">
            Finish signing in on the page that just opened. Chief is listening on this machine for
            the browser to come back.
          </p>
          {/* Shown as well as opened: if the browser did not open, this is the
              only way through, and it is a machine fact either way. */}
          <p className="mt-2 font-mono text-[12px] break-all text-muted-foreground" data-selectable>
            {prompt.url}
          </p>
          <p className="mt-2.5 flex items-center gap-2 micro text-muted-foreground">
            <Dots />
            Waiting for you to finish in the browser
          </p>
          <div className="mt-3">
            <Button variant="outline" size="sm" onClick={cancel}>
              Cancel
            </Button>
          </div>
        </div>
      )}

      {error !== null && (
        <p
          className="mt-4 rounded-md border border-destructive bg-destructive-surface px-3.5 py-3 text-[13px] leading-snug text-destructive-text"
          role="alert"
        >
          {error}
        </p>
      )}

      {/* Amber, not red: nothing failed. The user is the one who has to do
          something about it, which is exactly what amber means here. */}
      {notice !== null && (
        <p
          className="mt-4 rounded-md border border-attention bg-attention-surface px-3.5 py-3 text-[13px] leading-snug text-attention-text"
          role="status"
        >
          {notice}
        </p>
      )}

      {grants !== undefined && (
        <p className="mt-4 text-[13px] leading-snug text-muted-foreground">{grants}</p>
      )}

      <div className="mt-4">
        <Button
          size="sm"
          variant={accounts.length > 0 ? 'outline' : 'default'}
          onClick={() => connect(service, accounts.length > 0 ? 'another' : 'first')}
          disabled={signingIn || status === 'loading'}
        >
          {icon}
          {signInLabel}
        </Button>
      </div>

      {registrationHelp !== undefined && (
        <SignInRegistration
          service={service}
          name={title}
          signInLabel={signInLabel}
          where={registrationHelp}
        />
      )}

      {fallback?.(reload)}
    </SettingsSection>
  );
}
