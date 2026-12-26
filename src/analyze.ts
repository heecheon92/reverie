import { tokenFields, type Call, type Event, type TokenField } from "./omp.js";

export type Finding =
  | { kind: "repeatedRead" | "recurringBashError"; session: string; evidence: Pair[] }
  | { kind: "largeOutput"; session: string; result: number; bytes: number };

interface Pair {
  call: number;
  result: number;
}

export const suggestions = {
  repeatedRead: "Check for edits or branch changes between reads. If the file was unchanged, try reusing the earlier range.",
  recurringBashError: "Compare the first error with later attempts. If the cause persisted, try a prerequisite check before retrying.",
  largeOutput: "Check which lines informed the next step. Try a narrower query while keeping full diagnostics available.",
};

export function summary() {
  return {
    sessions: 0, assistantMessages: 0, auxiliaryCalls: 0,
    toolCalls: 0, toolResults: 0, matched: 0,
    successfulReads: 0, repeatedReads: 0, bashErrors: 0, bashTimeouts: 0,
    recurringBashGroups: 0, measuredOutputs: 0, largeOutputs: 0,
  };
}

type TokenMeasure = { sum: number | null; reported: number };
export function usage() {
  const result = {} as Record<TokenField, TokenMeasure>;
  for (const key of tokenFields) result[key] = { sum: null, reported: 0 };
  return result;
}

export function diagnostics() {
  return {
    rejectedFiles: 0, unreadableFiles: 0, malformed: 0, oversized: 0,
    missingTimestamp: 0, parentSessions: 0, inheritedEntriesSkipped: 0,
    unmatchedCalls: 0, unmatchedResults: 0, unknownOutcomes: 0,
  };
}

export interface Analysis {
  summary: ReturnType<typeof summary>;
  usage: ReturnType<typeof usage>;
  diagnostics: ReturnType<typeof diagnostics>;
  findings: Finding[];
  largeOutputBytes: number;
}

function append(groups: Map<string, Pair[]>, key: string, pair: Pair) {
  const group = groups.get(key);
  if (group) group.push(pair);
  else groups.set(key, [pair]);
}

// Accumulate only within one file and time window. Repeated requests can be legitimate.
export function analyze(events: Event[], session: string, report: Analysis) {
  const { summary, diagnostics, findings } = report;
  const pending = new Map<string, { call: Call; line: number } | null>();
  const reads = new Map<string, Pair[]>();
  const errors = new Map<string, Pair[]>();
  summary.sessions++;
  for (const event of events) {
    if (event.kind === "assistant" || event.kind === "auxiliary") {
      for (const key of tokenFields) {
        const n = event.usage[key];
        if (n === undefined) continue;
        const measure = report.usage[key];
        measure.reported++;
        measure.sum = (measure.sum ?? 0) + n;
      }
      if (event.kind === "auxiliary") {
        summary.auxiliaryCalls++;
        continue;
      }
      summary.assistantMessages++;
      for (const call of event.calls) {
        summary.toolCalls++;
        diagnostics.unmatchedCalls++;
        // Two open calls with the same ID cannot be paired reliably.
        pending.set(call.id, pending.has(call.id) ? null : { call, line: event.line });
      }
    }
    if (event.kind !== "result") continue;
    summary.toolResults++;
    if (event.outcome === "unknown") diagnostics.unknownOutcomes++;
    if (event.bytes !== null) {
      summary.measuredOutputs++;
      if (event.bytes >= report.largeOutputBytes) {
        summary.largeOutputs++;
        findings.push({ kind: "largeOutput", session, result: event.line, bytes: event.bytes });
      }
    }
    const read = event.name === "read" && event.outcome === "success";
    const bashError = event.name === "bash" && event.outcome === "error";
    if (read) summary.successfulReads++;
    if (bashError) summary.bashErrors++;
    if (event.name === "bash" && event.outcome === "timeout") summary.bashTimeouts++;

    const request = pending.get(event.id);
    if (!request || request.call.name !== event.name) {
      diagnostics.unmatchedResults++;
      continue;
    }
    pending.delete(event.id);
    diagnostics.unmatchedCalls--;
    summary.matched++;
    const pair = { call: request.line, result: event.line };
    const key = request.call.key;
    if (read && key) append(reads, key, pair);
    if (bashError && key) append(errors, key, pair);
  }
  for (const evidence of reads.values()) {
    if (evidence.length < 2) continue;
    summary.repeatedReads += evidence.length - 1;
    findings.push({ kind: "repeatedRead", session, evidence });
  }
  for (const evidence of errors.values()) {
    if (evidence.length < 2) continue;
    summary.recurringBashGroups++;
    findings.push({ kind: "recurringBashError", session, evidence });
  }
}
