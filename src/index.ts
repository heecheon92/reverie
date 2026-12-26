import { analyze, diagnostics, suggestions, summary, usage, type Finding } from "./analyze.js";
import { discover } from "./discover.js";
import { InputError } from "./errors.js";
import { readSession } from "./omp.js";

export { InputError };
export type { Finding };
export { formatReport } from "./format.js";

export interface ReflectOptions {
  sessions?: string;
  exclude?: readonly string[];
  last?: string;
  now?: Date;
  largeOutputBytes?: number;
  showSources?: boolean;
}

function timeWindow(last: string | undefined, now: Date) {
  if (last === undefined) return null;
  const match = /^([1-9]\d*)([dh])$/.exec(last);
  const end = now.getTime();
  const start = end - Number(match?.[1]) * (match?.[2] === "d" ? 24 : 1) * 3_600_000;
  if (!Number.isFinite(new Date(start).getTime())) {
    throw new InputError("Use a positive duration such as --last 7d or --last 24h.");
  }
  return { start, end };
}

/** Scan local OMP history once. No network, subprocesses, configuration changes or persisted index. */
export async function reflect(options: ReflectOptions = {}) {
  const window = timeWindow(options.last, options.now ?? new Date());
  const largeOutputBytes = options.largeOutputBytes ?? 16 * 1024;
  if (!Number.isSafeInteger(largeOutputBytes) || largeOutputBytes < 1) {
    throw new InputError("--large-output-bytes requires a positive integer.");
  }
  const { files, excluded, unreadableDirectories } = await discover(options.sessions, options.exclude ?? []);
  const report = {
    schemaVersion: 1,
    window: window && { from: new Date(window.start).toISOString(), to: new Date(window.end).toISOString() },
    largeOutputBytes,
    scan: { files: files.length, excluded, unreadableDirectories, outsideWindow: 0, empty: 0 },
    summary: summary(),
    usage: usage(),
    diagnostics: diagnostics(),
    findings: [] as Finding[],
    suggestions: {} as Partial<typeof suggestions>,
    sources: options.showSources ? {} as Record<string, string> : undefined,
  };

  for (const [i, file] of files.entries()) {
    let session;
    try {
      session = await readSession(file.path);
    } catch (error) {
      if (!(error instanceof Error && "code" in error)) throw error;
      report.diagnostics.unreadableFiles++;
      continue;
    }
    if (!session) {
      report.diagnostics.rejectedFiles++;
      continue;
    }
    const { diagnostics } = report;
    diagnostics.malformed += session.malformed;
    diagnostics.oversized += session.oversized;
    diagnostics.inheritedEntriesSkipped += session.inherited;
    if (session.events.length === 0) {
      report.scan.empty++;
      continue;
    }
    const events = session.events.filter(({ time }) => {
      if (time === null) diagnostics.missingTimestamp++;
      return !window || (time !== null && time >= window.start && time <= window.end);
    });
    if (!events.length) {
      report.scan.outsideWindow++;
      continue;
    }
    const alias = "S" + (i + 1);
    if (report.sources) report.sources[alias] = file.relative;
    if (session.parent) diagnostics.parentSessions++;
    analyze(events, alias, report);
  }
  for (const { kind } of report.findings) report.suggestions[kind] = suggestions[kind];
  return report;
}

export type Report = Awaited<ReturnType<typeof reflect>>;
