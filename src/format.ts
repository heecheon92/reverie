import type { Finding, Report } from "./index.js";
import { tokenFields, type TokenField } from "./omp.js";

const tokens: Record<TokenField, string> = {
  input: "Input", output: "Output", cacheRead: "Cache read", cacheWrite: "Cache write", totalTokens: "Total",
};

const labels = {
  repeatedRead: "Repeated reads",
  recurringBashError: "Recurring bash errors",
  largeOutput: "Large outputs",
};

const number = (n: number) => n.toLocaleString("en-US");
const score = (f: Finding) => f.kind === "largeOutput" ? f.bytes : f.evidence.length;

function evidence(f: Finding): string {
  if (f.kind === "largeOutput") return `${number(f.bytes)} bytes at ${f.session}:${f.result}`;
  const refs = f.evidence.slice(0, 4).map(pair => `${pair.call}→${pair.result}`);
  return `${number(f.evidence.length)} occurrences in ${f.session} · ${refs.join(", ")}${f.evidence.length > 4 ? ", …" : ""}`;
}

function quotePath(path: string) {
  // Even opt-in filenames can contain terminal control sequences or bidi overrides.
  return JSON.stringify(path).replace(/[\u007f-\u009f\u2028-\u202e\u2066-\u2069]/g,
    c => "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0"));
}

export function formatReport(report: Report): string {
  const { summary: s, diagnostics: d, scan, usage, window } = report;
  const lines = [
    "Reverie · OMP retrospective",
    window ? `${window.from} through ${window.to}` : "All recorded dates",
    "",
    `Sessions analyzed ${s.sessions} · Files scanned ${scan.files} · Exclusions matched ${scan.excluded}`,
  ];
  if (s.sessions === 0) lines.push("No matching session activity. Check the source and time window.");
  else {
    lines.push(
      `Tool calls ${number(s.toolCalls)} · Results ${number(s.toolResults)} · Matched pairs ${number(s.matched)}`,
      `Repeated reads ${s.repeatedReads} · Successful read results ${s.successfulReads}`,
      `Recorded bash errors ${s.bashErrors} · Recurring commands ${s.recurringBashGroups} · Timeouts ${s.bashTimeouts}`,
      `Large outputs ${s.largeOutputs} (≥ ${number(report.largeOutputBytes)} bytes) · Results with text ${s.measuredOutputs}`,
      "",
      `Reported tokens · Assistant messages ${s.assistantMessages} · Auxiliary calls ${s.auxiliaryCalls}`,
    );
    const count = s.assistantMessages + s.auxiliaryCalls;
    for (const key of tokenFields) {
      const { sum, reported } = usage[key];
      const coverage = reported === count ? "" : ` (partial, ${reported}/${count})`;
      lines.push(`  ${tokens[key].padEnd(12)} ${sum === null ? "unavailable" : number(sum) + coverage}`);
    }
  }
  const notes = [
    [scan.outsideWindow, "files without activity in window"],
    [scan.empty, "files without activity"],
    [scan.unreadableDirectories, "unreadable directories"],
    [d.rejectedFiles, "invalid or unsupported files"],
    [d.unreadableFiles, "unreadable files"],
    [d.malformed, "malformed records or blocks"],
    [d.oversized, "lines over 16 MiB skipped"],
    [d.missingTimestamp, "undated events " + (window ? "excluded" : "included")],
    [d.parentSessions, "sessions with a parent (possible overlap)"],
    [d.inheritedEntriesSkipped, "inherited entries skipped"],
    [d.unmatchedCalls, "unmatched calls"],
    [d.unmatchedResults, "unmatched results"],
    [d.unknownOutcomes, "unknown result outcomes"],
  ] as const;
  const warnings = notes.filter(([n]) => n).map(([n, label]) => n + " " + label);
  if (warnings.length) lines.push("", "Coverage", ...warnings.map(w => "  " + w));
  if (report.findings.length) {
    lines.push("", "Worth checking · evidence uses call→result or result line numbers");
    for (const kind of Object.keys(labels) as (keyof typeof labels)[]) {
      const items = report.findings.filter(f => f.kind === kind).sort((a, b) => score(b) - score(a));
      if (!items.length) continue;
      lines.push("", labels[kind], ...items.slice(0, 3).map(f => "  " + evidence(f)));
      if (items.length > 3) lines.push(`  + ${items.length - 3} more in --json`);
      lines.push("  " + report.suggestions[kind]);
    }
    if (!report.sources) lines.push("", "Use --show-sources locally to map S numbers to filenames.");
  } else if (s.sessions) lines.push("", "No patterns met the reporting criteria.");
  if (report.sources && s.sessions) {
    lines.push("", "Source files (private)");
    for (const [alias, path] of Object.entries(report.sources)) lines.push("  " + alias + " " + quotePath(path));
  }
  return lines.join("\n");
}
