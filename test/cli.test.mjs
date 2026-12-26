import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

const demo = "test/fixtures/demo.jsonl";
function cli(...args) {
  return spawnSync(process.execPath, ["dist/cli.js", ...args], { encoding: "utf8" });
}

test("CLI provides help, readable summaries and scriptable JSON", () => {
  assert.match(cli("--help").stdout, /reverie reflect/);
  const text = cli("reflect", "--sessions", demo);
  assert.equal(text.status, 0);
  assert.match(text.stdout, /Recurring bash errors/);
  assert.doesNotMatch(text.stdout, /npm test|package.json|demo.jsonl/);
  const json = cli("reflect", "--sessions", demo, "--json", "--show-sources");
  assert.equal(json.status, 0);
  assert.equal(json.stderr, "");
  assert.equal(JSON.parse(json.stdout).sources.S1, "demo.jsonl");
  assert.equal(JSON.parse(json.stdout).summary.repeatedReads, 1);
  assert.doesNotMatch(json.stdout, /npm test|package.json/);
});

test("CLI distinguishes empty selection from rejected files", async t => {
  const root = await mkdtemp(join(tmpdir(), "reverie-cli-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const empty = cli("reflect", "--sessions", root);
  assert.equal(empty.status, 0);
  assert.match(empty.stdout, /No matching/);
  await writeFile(join(root, "private.jsonl"), "invalid");
  const bad = cli("reflect", "--sessions", root, "--json");
  assert.equal(bad.status, 1);
  assert.equal(JSON.parse(bad.stdout).diagnostics.rejectedFiles, 1);
  assert.doesNotMatch(bad.stdout + bad.stderr, /private/);
  const excluded = cli("reflect", "--sessions", root, "--exclude", "private.jsonl", "--json");
  assert.equal(excluded.status, 0);
  assert.equal(JSON.parse(excluded.stdout).scan.excluded, 1);
});

test("CLI rejects mistakes without echoing private arguments", () => {
  for (const args of [
    ["--sessions", "nonexistent-private.jsonl"], ["--last", "0h"], ["--last", "1w"],
    ["--large-output-bytes", "-1"], ["--private"], ["--sessions", demo, "--sessions", "private"],
  ]) {
    const r = cli("reflect", ...args);
    assert.equal(r.status, 2);
    assert.equal(r.stdout, "");
    assert.doesNotMatch(r.stderr, /private|node_modules|\n +at /);
  }
});
