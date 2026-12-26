import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { formatReport, reflect } from "../dist/index.js";

const header = { type: "session", id: "private-id", cwd: "/private", version: 3 };
const message = (message, timestamp = "2026-01-01T12:00:00Z") => ({ type: "message", timestamp, message });
const assistant = (content, usage) => message({ role: "assistant", content, usage });
const call = (id, name, args) => ({ type: "toolCall", name, id, arguments: args });
const read = (id, args) => call(id, "read", { path: "private", ...args });
const bash = id => call(id, "bash", { command: "echo private" });
const result = (toolCallId, toolName, isError, details, content = []) =>
  message({ role: "toolResult", toolCallId, toolName, isError, details, content });
const text = text => ({ type: "text", text });

async function history(t, ...files) {
  const root = await mkdtemp(join(tmpdir(), "reverie-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const [i, records] of files.entries()) {
    // CRLF and no trailing newline are deliberate.
    const content = records.map(r => typeof r === "string" ? r : JSON.stringify(r)).join("\r\n");
    await writeFile(join(root, "private-" + i + ".jsonl"), content);
  }
  return root;
}

test("demo pairs out-of-order results and links every finding to physical lines", async () => {
  const r = await reflect({ sessions: "test/fixtures/demo.jsonl", largeOutputBytes: 100 });
  assert.equal(r.summary.matched, 4);
  assert.equal(r.summary.repeatedReads, 1);
  assert.equal(r.summary.bashErrors, 2);
  assert.equal(r.summary.recurringBashGroups, 1);
  assert.equal(r.summary.largeOutputs, 1);
  assert.deepEqual(r.findings.map(f => f.evidence ?? f.result), [
    4, [{ call: 3, result: 5 }, { call: 6, result: 7 }],
    [{ call: 3, result: 4 }, { call: 6, result: 8 }],
  ]);
  assert.equal(Object.keys(r.suggestions).length, 3);
  assert.match(formatReport(r), /3→5, 6→7/);
});

test("reported subtotals distinguish zero, incomplete and absent usage", async t => {
  const sessions = await history(t, [
    { type: "title", v: 1, title: "private" }, header, "",
    assistant([], { input: 0, output: 3, cacheRead: -1, cacheWrite: "99" }),
    assistant([], undefined),
    { type: "model_usage", usage: { input: 4, cacheRead: 0 } },
  ]);
  const r = await reflect({ sessions });
  assert.equal(r.summary.assistantMessages, 2);
  assert.equal(r.summary.auxiliaryCalls, 1);
  assert.deepEqual(r.usage, {
    input: { sum: 4, reported: 2 }, output: { sum: 3, reported: 1 },
    cacheRead: { sum: 0, reported: 1 }, cacheWrite: { sum: null, reported: 0 },
    totalTokens: { sum: null, reported: 0 },
  });
  assert.match(formatReport(r), /unavailable/);
});

test("window applies to activity within old sessions, includes endpoints and rejects future or undated events", async t => {
  const last = "1d";
  const now = new Date("2026-01-02T12:00:00Z");
  const sessions = await history(t, [
    { ...header, timestamp: "2020-01-01T00:00:00Z" },
    { ...assistant([read("old")]), timestamp: "2026-01-01T11:59:59Z" },
    result("old", "read", false),
    { ...assistant([]), timestamp: undefined, message: { role: "assistant", content: [], timestamp: +now } },
    { ...assistant([]), timestamp: "2026-01-02T12:00:00.001Z" },
    { ...assistant([]), timestamp: "invalid" },
  ], [header, { ...assistant([]), timestamp: "2025-12-25T00:00:00Z" }]);
  const r = await reflect({ sessions, now, last });
  assert.equal(r.summary.sessions, 1);
  assert.equal(r.summary.assistantMessages, 1);
  assert.equal(r.diagnostics.unmatchedResults, 1);
  assert.equal(r.diagnostics.missingTimestamp, 1);
  assert.equal(r.scan.outsideWindow, 1);
  assert.deepEqual(await reflect({ sessions, last: "24h", now }), r);
  assert.equal((await reflect({ sessions })).summary.assistantMessages, 5);
});

test("separate successful equal reads from other ranges, errors, URIs and sessions", async t => {
  const records = [
    header,
    assistant([read("1", { limit: 1, offset: 2 }), read("2", { offset: 2, limit: 1 }),
      read("3", { offset: 3, limit: 1 }), read("4", { offset: 3, limit: 1 }),
      read("5", { path: "https://example.org" }), read("6", { path: "https://example.org" })]),
    ...["2", "1", "3", "5", "6"].map(id => result(id, "read", false)),
    result("4", "read", true),
  ];
  const sessions = await history(t, records, [{ ...header, id: "other" }, ...records.slice(1)]);
  const r = await reflect({ sessions });
  assert.equal(r.summary.repeatedReads, 2);
  assert.deepEqual(r.findings.map(f => f.session), ["S1", "S2"]);
  assert.equal(r.summary.successfulReads, 10);
});

test("count all recorded bash errors, grouping only matched commands and separating timeouts", async t => {
  const sessions = await history(t, [header, assistant(["1", "2", "3", "4", "5", "6"].map(bash)),
    result("2", "bash", false, { exitCode: 2 }), result("1", "bash", true),
    result("3", "bash", true, { timedOut: true }), result("4", "bash", undefined),
    result("5", "bash", false), result("6", "other", true), result("orphan", "bash", true),
    message({ role: "bashExecution", exitCode: 1, command: "echo private" })]);
  const r = await reflect({ sessions });
  assert.equal(r.summary.bashErrors, 3);
  assert.equal(r.summary.bashTimeouts, 1);
  assert.equal(r.diagnostics.unknownOutcomes, 1);
  assert.equal(r.diagnostics.unmatchedCalls, 1);
  assert.equal(r.diagnostics.unmatchedResults, 2);
  assert.deepEqual(r.findings[0].evidence, [{ call: 2, result: 3 }, { call: 2, result: 4 }]);
});

test("inline UTF-8 bytes include all text blocks, excluding images and details", async t => {
  const sessions = await history(t, [header, result("a", "other", false, { raw: "private" },
    [text("🌙"), text("꿈"), { type: "image", data: "private" }]), result("b", "other", false)]);
  const r = await reflect({ sessions, largeOutputBytes: 7 });
  assert.deepEqual(r.findings, [{ kind: "largeOutput", bytes: 7, session: "S1", result: 2 }]);
  assert.equal(r.summary.measuredOutputs, 1);
  assert.equal((await reflect({ sessions, largeOutputBytes: 8 })).summary.largeOutputs, 0);
});

test("skip inherited prefix and reject ambiguous or unsupported files", async t => {
  const fork = { ...header, parentSession: "parent", inheritedThroughEntryId: "stop" };
  const sessions = await history(t,
    [fork, assistant([bash("1")]), { ...result("1", "bash", true), id: "stop" }, assistant([])],
    [fork, assistant([])], [header, header], [{ ...header, version: 4 }], [assistant([])], [],
    [{ type: "session", id: "legacy" }, assistant([])]);
  const r = await reflect({ sessions });
  assert.equal(r.diagnostics.rejectedFiles, 5);
  assert.equal(r.diagnostics.parentSessions, 1);
  assert.equal(r.diagnostics.inheritedEntriesSkipped, 2);
  assert.equal(r.summary.sessions, 2);
  assert.equal(r.summary.toolCalls, 0);
});

test("recover after damaged and oversized lines and report a torn final entry", async t => {
  const sessions = await history(t, [header, "x".repeat(16 * 1024 * 1024 + 1), "null", "",
    assistant([bash("1")]), result("1", "bash", true, {}, [text("한글")]), '{"type":']);
  const r = await reflect({ sessions, largeOutputBytes: 6 });
  assert.equal(r.diagnostics.malformed, 2);
  assert.equal(r.diagnostics.oversized, 1);
  assert.equal(r.findings[0].result, 6);
  assert.equal(r.summary.bashErrors, 1);
});

test("trace content stays inert and private, evidence is opt-in by filename, originals stay intact", async t => {
  const sessions = await history(t, [header, message({ role: "user", content: "private" }),
    assistant([call("private", "bash", { command: "touch private" }), read("private-read")]),
    result("private", "bash", true, {}, [text("private")]), result("private-read", "read", false),
    result("unknown", "private-tool", true, {}, [text("private")]), "private"]);
  const path = join(sessions, "private-0.jsonl");
  const original = await readFile(path);
  const r = await reflect({ sessions, largeOutputBytes: 1 });
  assert.doesNotMatch(JSON.stringify(r) + formatReport(r), /private|touch/);
  const visible = await reflect({ sessions, showSources: true });
  assert.deepEqual(visible.sources, { S1: "private-0.jsonl" });
  assert.doesNotMatch(JSON.stringify(visible), /private-id|private-tool|touch/);
  assert.deepEqual(await readdir(sessions), ["private-0.jsonl"]);
  assert.deepEqual(await readFile(path), original);
});

test("disregard nested arguments and ambiguous call IDs without losing valid observations", async t => {
  const nested = JSON.stringify(assistant([read("deep", { range: 0 })]))
    .replace('"range":0', '"range":' + "[".repeat(12000) + "0" + "]".repeat(12000));
  const sessions = await history(t, [header, nested, result("deep", "read", false),
    assistant([bash("dup"), bash("dup")]), result("dup", "bash", true),
    assistant([bash("ok")]), result("ok", "bash", true)]);
  const r = await reflect({ sessions });
  assert.equal(r.summary.successfulReads, 1);
  assert.equal(r.summary.bashErrors, 2);
  assert.equal(r.diagnostics.unmatchedResults, 1);
  assert.equal(r.diagnostics.unmatchedCalls, 2);
  assert.equal(r.summary.recurringBashGroups, 0);
});
