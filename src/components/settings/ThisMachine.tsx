import { useCallback, useEffect, useState } from 'react';

import { SettingsSection } from '@/components/settings/SettingsSection';
import { Dots } from '@/components/ui/activity';
import { Button } from '@/components/ui/button';
import { Chip } from '@/components/ui/chip';
import { runDoctor, type Report } from '@/lib/doctor';

/** Machine facts read in the units a person thinks in. */
function gigabytes(mebibytes: number): string {
  return `${(mebibytes / 1024).toFixed(1)} GB`;
}

/** Seconds, to one decimal place, from milliseconds. */
function seconds(ms: number): string {
  return `${(ms / 1000).toFixed(1)}s`;
}

/**
 * What Chief worked out about this machine, and what it measured.
 *
 * Opens with whatever was recorded last rather than spending a generation on
 * every visit. "Measure again" is the only thing here that costs anything, and
 * it says so.
 */
export function ThisMachine() {
  const [report, setReport] = useState<Report | null>(null);
  const [measuring, setMeasuring] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(async (remeasure: boolean) => {
    setProblem(null);
    if (remeasure) setMeasuring(true);

    try {
      setReport(await runDoctor(remeasure));
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setMeasuring(false);
    }
  }, []);

  useEffect(() => {
    let live = true;
    runDoctor(false)
      .then((found) => {
        if (live) setReport(found);
      })
      .catch((error: unknown) => {
        if (live) setProblem(error instanceof Error ? error.message : String(error));
      });
    return () => {
      live = false;
    };
  }, []);

  const measurement = report?.measurement ?? null;

  return (
    <SettingsSection
      title="This machine"
      description="Chief looked at the memory and cores here and chose a model that fits. Nothing about this leaves the machine."
      state={
        report ? <Chip tone="machine">{report.tier}</Chip> : <Chip tone="quiet">Checking</Chip>
      }
    >
      {report && (
        <dl className="mt-3 grid grid-cols-[max-content_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm">
          <dt className="pt-1 micro text-muted-foreground">Memory</dt>
          <dd className="font-mono text-[13px]">{gigabytes(report.memoryMb)}</dd>
          <dt className="pt-1 micro text-muted-foreground">Cores</dt>
          <dd className="font-mono text-[13px]">{report.cores}</dd>
          <dt className="pt-1 micro text-muted-foreground">Window</dt>
          <dd className="font-mono text-[13px]">{report.contextSize} tokens</dd>
          {/* Stated rather than capped. llama.cpp has no allocation cap, so
              what the engine holds is chosen by the tier, this window and KV
              precision — and showing the arithmetic is what makes it a choice
              rather than a surprise on a machine with 8 GB. */}
          <dt className="pt-1 micro text-muted-foreground">Holds</dt>
          <dd className="font-mono text-[13px]">
            {gigabytes(report.residentMb)} · {report.kvCacheMb} MiB cache
          </dd>
          {measurement && (
            <>
              <dt className="pt-1 micro text-muted-foreground">First reply</dt>
              <dd className="font-mono text-[13px]">{seconds(measurement.firstTokenMs)}</dd>
              {measurement.warmFirstTokenMs !== null && (
                <>
                  {/* The number the specification's 1.5s target could sensibly
                      have been about: only the part of the prompt that changed
                      is read. Cold, 2,000 tokens is a minute or more. */}
                  <dt className="pt-1 micro text-muted-foreground">Warm reply</dt>
                  <dd className="font-mono text-[13px]">{seconds(measurement.warmFirstTokenMs)}</dd>
                </>
              )}
              <dt className="pt-1 micro text-muted-foreground">Writing</dt>
              <dd className="font-mono text-[13px]">
                {Math.round(report.charactersPerSecond ?? 0)} chars/s
              </dd>
            </>
          )}
        </dl>
      )}

      {!measurement && report && (
        <p className="mt-3 text-sm text-muted-foreground">This machine has not been timed yet.</p>
      )}

      {problem && <p className="mt-3 text-sm text-attention-text">{problem}</p>}

      <Button
        size="sm"
        variant="secondary"
        className="mt-3"
        onClick={() => void load(true)}
        disabled={measuring}
      >
        {measuring ? <Dots /> : null}
        {measuring ? 'Measuring…' : 'Measure again'}
      </Button>
    </SettingsSection>
  );
}
