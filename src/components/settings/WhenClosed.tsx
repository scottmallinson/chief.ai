import { useEffect, useState } from 'react';

import { SettingsSection } from '@/components/settings/SettingsSection';
import { Chip } from '@/components/ui/chip';
import {
  launchAtLogin,
  setKeepRunning,
  setLaunchAtLogin,
  windowBehaviour,
  type WindowBehaviour,
} from '@/lib/background';

/**
 * Whether closing the window leaves Chief running in the tray.
 *
 * The first close asks; this is where the answer can be changed afterwards. A
 * machine with no tray is told so rather than offered a switch that does
 * nothing: hiding a window with no icon to bring it back would leave a process
 * nobody can reach.
 */
export function WhenClosed() {
  const [behaviour, setBehaviour] = useState<WindowBehaviour | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;

    windowBehaviour()
      .then((current) => {
        if (!cancelled) setBehaviour(current);
      })
      .catch((error: unknown) => {
        if (!cancelled) setProblem(error instanceof Error ? error.message : String(error));
      });

    return () => {
      cancelled = true;
    };
  }, []);

  const choose = async (keepRunning: boolean) => {
    if (behaviour === null) return;

    try {
      await setKeepRunning(keepRunning);
      setBehaviour({ ...behaviour, keepRunning });
      setProblem(null);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <SettingsSection
      title="In the background"
      description="Chief can keep running in the background so the work log, today's brief and drafts are ready when you open it. It reads the same accounts either way, and the model gives its memory back when it is not being used."
      state={
        behaviour === null ? (
          <Chip tone="quiet">Checking</Chip>
        ) : !behaviour.tray ? (
          <Chip tone="quiet">Quits</Chip>
        ) : behaviour.keepRunning === true ? (
          <Chip tone="verified" dot>
            Keeps running
          </Chip>
        ) : behaviour.keepRunning === false ? (
          <Chip tone="quiet">Quits</Chip>
        ) : (
          <Chip tone="quiet">Not chosen</Chip>
        )
      }
    >
      {behaviour !== null && !behaviour.tray && (
        <p className="mt-3 text-sm text-muted-foreground">
          This desktop has no {behaviour.trayName} Chief could put an icon in, so closing the window
          quits Chief.
        </p>
      )}

      {behaviour?.tray && (
        <>
          <label className="mt-3 flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={behaviour.keepRunning === true}
              onChange={(event) => void choose(event.target.checked)}
              className="size-4 accent-primary"
            />
            Keep running in the {behaviour.trayName} when the window is closed
          </label>
          <p className="mt-2 text-[13px] leading-snug text-muted-foreground">
            {behaviour.keepRunning === null
              ? 'Chief will ask the first time you close the window. '
              : ''}
            Quit Chief from its icon in the {behaviour.trayName}. Opening Chief again brings the
            window back.
          </p>
        </>
      )}

      {problem && <p className="mt-3 text-sm text-attention-text">{problem}</p>}

      {behaviour !== null && <LaunchAtLogin behaviour={behaviour} />}
    </SettingsSection>
  );
}

/**
 * Opening Chief at login. Off until the user turns it on.
 *
 * Read from the operating system's own login entry rather than from a stored
 * setting, so the box cannot say one thing while the machine does another.
 */
function LaunchAtLogin({ behaviour }: { behaviour: WindowBehaviour }) {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;

    launchAtLogin()
      .then((current) => {
        if (!cancelled) setEnabled(current);
      })
      .catch((error: unknown) => {
        if (!cancelled) setProblem(error instanceof Error ? error.message : String(error));
      });

    return () => {
      cancelled = true;
    };
  }, []);

  const choose = async (next: boolean) => {
    try {
      await setLaunchAtLogin(next);
      setEnabled(next);
      setProblem(null);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <div className="mt-4 border-t border-border pt-3">
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={enabled === true}
          disabled={enabled === null}
          onChange={(event) => void choose(event.target.checked)}
          className="size-4 accent-primary"
        />
        Open Chief when you log in
      </label>
      <p className="mt-2 text-[13px] leading-snug text-muted-foreground">
        {behaviour.tray
          ? `It starts in the ${behaviour.trayName} without opening a window, so today's brief is written before you look for it. `
          : ''}
        This adds Chief to this computer&apos;s login items; turning it off takes it out again.
      </p>
      {problem && <p className="mt-2 text-sm text-attention-text">{problem}</p>}
    </div>
  );
}
