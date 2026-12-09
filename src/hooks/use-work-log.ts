import { useCallback, useEffect, useState } from 'react';

import { listWorkLogs, type WorkLogEntry } from '@/lib/work-log';

type Status = 'loading' | 'ready' | 'error';

interface UseWorkLog {
  entries: WorkLogEntry[];
  status: Status;
  error: string | null;
  reload: () => void;
}

/** Load the work log from the local database, newest first. */
export function useWorkLog(): UseWorkLog {
  const [entries, setEntries] = useState<WorkLogEntry[]>([]);
  const [status, setStatus] = useState<Status>('loading');
  const [error, setError] = useState<string | null>(null);

  // Reads the log and sets state only when the answer arrives. The screen
  // starts as 'loading', so the first read has nothing to announce.
  const fetchLog = useCallback(() => {
    let cancelled = false;

    listWorkLogs()
      .then((loaded) => {
        if (cancelled) return;
        setEntries(loaded);
        setStatus('ready');
      })
      .catch((cause: unknown) => {
        if (cancelled) return;
        setError(cause instanceof Error ? cause.message : String(cause));
        setStatus('error');
      });

    return () => {
      cancelled = true;
    };
  }, []);

  const load = useCallback(() => {
    setStatus('loading');
    setError(null);
    return fetchLog();
  }, [fetchLog]);

  useEffect(() => fetchLog(), [fetchLog]);

  return { entries, status, error, reload: load };
}
