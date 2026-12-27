import { useState } from 'react';

import { DisconnectAccount } from '@/components/DisconnectAccount';
import { Freshness } from '@/components/Freshness';
import { accountName, type Account } from '@/lib/integrations';
import type { SyncState } from '@/lib/sync-state';

const connectedFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' });

/**
 * How long a name may be. A row is a field beside a button inside a 680px
 * measure, and a name with no end to it takes the field down to nothing.
 */
const NAME_LIMIT = 40;

/** One connected account: what it is called, since when, and how to remove it. */
export function ConnectedAccount({
  account,
  onRename,
  onDisconnect,
  leaving,
  sync,
  onReconnect,
}: {
  account: Account;
  onRename: (accountId: number, label: string | null) => Promise<boolean>;
  onDisconnect: (accountId: number) => void;
  /** This account is being forgotten. Nothing else on the screen cares. */
  leaving: boolean;
  /** How fresh it is, or undefined if it has never been read. */
  sync: SyncState | undefined;
  onReconnect: () => void;
}) {
  const since = new Date(account.connectedAt);
  const identity = account.identity ?? account.accountKey;
  const [name, setName] = useState(account.label ?? '');

  // Committed on blur rather than per keystroke: naming an account is not
  // worth a database write per character.
  const commit = (value: string) => {
    const label = value.trim() === '' ? null : value.trim();

    if (label === account.label) return;

    void onRename(account.id, label).then((saved) => {
      // A name the database refused is not the name. Putting the stored one
      // back keeps the field honest about what Chief holds, and stops every
      // later blur re-firing a write that has already been refused once.
      if (!saved) setName(account.label ?? '');
    });
  };

  return (
    <div className="border-t border-border py-3">
      {/* The field and the button are one line, so they are one flex row.
          Centring the button against the whole column instead — the field
          with its caption under it — put it half a caption low, which is
          visible at a glance and was 8px. */}
      <div className="flex items-center gap-4">
        <input
          type="text"
          aria-label={`Name for ${identity}`}
          value={name}
          placeholder={identity}
          maxLength={NAME_LIMIT}
          onChange={(event) => setName(event.target.value)}
          onBlur={(event) => commit(event.target.value)}
          className="min-w-0 flex-1 rounded-md border border-input bg-background px-2 py-1 text-sm font-medium transition-colors duration-[120ms] ease-instrument placeholder:font-normal placeholder:text-muted-foreground hover:border-ring"
        />
        <DisconnectAccount
          accountId={account.id}
          name={accountName(account)}
          verb="Disconnect"
          leaving={leaving}
          onConfirm={onDisconnect}
        />
      </div>
      <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 px-[9px] micro text-muted-foreground">
        <span>
          {Number.isNaN(since.getTime())
            ? 'Connected'
            : `Connected ${connectedFormat.format(since)}`}
        </span>
        <span aria-hidden>·</span>
        <Freshness state={sync} onReconnect={onReconnect} />
      </p>
    </div>
  );
}
