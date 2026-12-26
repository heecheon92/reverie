import assert from "node:assert/strict";
import { chmod, mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { discover } from "../dist/discover.js";
import { InputError } from "../dist/errors.js";

async function fixture(t, names) {
  const root = await mkdtemp(join(tmpdir(), "reverie-discover-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const name of names) {
    const path = join(root, name);
    await mkdir(dirname(path), { recursive: true });
    await writeFile(path, "");
  }
  return root;
}

test("scans one level, skipping sidecars, and excludes only exact matches", async t => {
  const root = await fixture(t, [
    "z.jsonl", "a/2.jsonl", "a/1.jsonl", "a/deeper/log.jsonl", "a/notes.txt",
    "private/1.jsonl", "private/2.jsonl", "private-more/1.jsonl",
    "parent.jsonl", "parent/child.jsonl",
  ]);
  const result = await discover(root, ["private", "a/2.jsonl", "parent.jsonl"]);
  assert.deepEqual(result, {
    files: ["a/1.jsonl", "private-more/1.jsonl", "z.jsonl"].map(relative => ({
      relative, path: join(root, relative),
    })),
    excluded: 3,
    unreadableDirectories: 0,
  });
});

test("a single file uses its basename as the exclusion key", async t => {
  const root = await fixture(t, ["one.jsonl", "two.jsonl"]);
  const path = join(root, "one.jsonl");
  assert.deepEqual((await discover(path, [])).files, [{ path, relative: "one.jsonl" }]);
  assert.deepEqual(await discover(path, ["one.jsonl"]), {
    files: [], excluded: 1, unreadableDirectories: 0,
  });
});

test("does not follow file or directory links", { skip: process.platform === "win32" }, async t => {
  const root = await fixture(t, ["real/session.jsonl"]);
  const link = join(root, "alias.jsonl");
  await symlink(join(root, "real/session.jsonl"), link);
  await symlink(join(root, "real"), join(root, "project"));
  assert.equal((await discover(root, [])).files.length, 1);
  await assert.rejects(discover(link, []), InputError);
  await assert.rejects(discover(join(root, "project"), []), InputError);
});

test("reports unreadable buckets without entering excluded ones", {
  skip: process.platform === "win32" || process.getuid() === 0,
}, async t => {
  const root = await fixture(t, ["locked/one.jsonl", "two.jsonl"]);
  const locked = join(root, "locked");
  await chmod(locked, 0);
  try {
    const result = await discover(root, []);
    assert.equal(result.files.length, 1);
    assert.equal(result.unreadableDirectories, 1);
    assert.equal((await discover(root, ["locked"])).unreadableDirectories, 0);
    await assert.rejects(discover(locked, []), InputError);
  } finally {
    await chmod(locked, 0o700);
  }
});

test("invalid roots and unsafe exclusions fail without disclosing input", async t => {
  const root = await fixture(t, ["private.txt"]);
  const safe = error => error instanceof InputError && !error.message.includes("private");
  for (const path of ["", join(root, "private.txt"), join(root, "private.jsonl")]) {
    await assert.rejects(discover(path, []), safe);
  }
  for (const name of ["", "../private", "private/..", "private\\a", "/private", "C:/private", "private*"]) {
    await assert.rejects(discover(root, [name]), safe);
  }
});

test("OMP selects a single data root and honors explicit overrides", async t => {
  const root = await fixture(t, [
    ".omp/agent/sessions/default.jsonl", "custom/agent/sessions/custom.jsonl",
    "custom/profiles/work/agent/sessions/work.jsonl", "other/sessions/other.jsonl",
    "data/omp/sessions/xdg.jsonl", "data/omp/profiles/migrated/sessions/migrated.jsonl",
  ]);
  for (const key of ["HOME", "USERPROFILE", "PI_CONFIG_DIR", "PI_CODING_AGENT_DIR", "PI_PROFILE", "OMP_PROFILE", "XDG_DATA_HOME"]) {
    const saved = process.env[key];
    t.after(() => {
      if (saved === undefined) delete process.env[key];
      else process.env[key] = saved;
    });
    delete process.env[key];
  }
  process.env.HOME = process.env.USERPROFILE = root;
  const expect = async name => {
    const { files } = await discover(undefined, []);
    assert.deepEqual(files.map(file => file.relative), [name + ".jsonl"]);
  };
  await expect("default");
  process.env.PI_CONFIG_DIR = "custom";
  await expect("custom");
  process.env.XDG_DATA_HOME = join(root, "data");
  const usesXdg = ["linux", "darwin"].includes(process.platform);
  await expect(usesXdg ? "xdg" : "custom");
  process.env.PI_CODING_AGENT_DIR = join(root, "other");
  await expect("other");
  process.env.PI_PROFILE = "work";
  await expect("work");
  process.env.OMP_PROFILE = "";
  await expect("other");
  if (usesXdg) {
    process.env.OMP_PROFILE = "migrated";
    await expect("migrated");
  }
  process.env.OMP_PROFILE = "../invalid";
  await assert.rejects(discover(undefined, []), InputError);
  assert.equal((await discover(join(root, "other/sessions"), [])).files.length, 1);
});

test("an unmatched exclusion stops discovery before any sessions are opened", async t => {
  const root = await fixture(t, ["project/a.jsonl"]);
  for (const name of ["Project", "project/b.jsonl", "a.jsonl"]) {
    await assert.rejects(discover(root, [name]), /did not match/);
  }
  await assert.rejects(discover(join(root, "project/a.jsonl"), ["b.jsonl"]), /did not match/);
});
