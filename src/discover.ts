import { constants, existsSync, type Dirent } from "node:fs";
import { access, lstat, readdir } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join, resolve } from "node:path";
import { InputError } from "./errors.js";

type Discovery = {
  files: { path: string; relative: string }[];
  excluded: number;
  unreadableDirectories: number;
};

function validProfile(name: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{0,63}$/.test(name) &&
    !name.endsWith(".") && !/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/.test(name);
}

// Follow OMP 19.8.14's session data root. Never merge profiles or probe other stores.
function defaultRoot(): string {
  const env = process.env;
  const profile = (env.OMP_PROFILE ?? env.PI_PROFILE ?? "").trim();
  const named = profile !== "" && profile !== "default";
  if (named && !validProfile(profile)) {
    throw new InputError("Invalid OMP profile. Specify a session path with --sessions.");
  }

  const config = join(homedir(), env.PI_CONFIG_DIR || ".omp");
  const suffix = named ? ["profiles", profile] : [];
  const agent = join(config, ...suffix, "agent");
  const override = env.PI_CODING_AGENT_DIR;
  const legacy = env.PI_PROFILE?.trim();
  // Selecting the default can leave an inherited agent directory from a named profile.
  const inherited = legacy && legacy !== "default" && validProfile(legacy) &&
    override === join(config, "profiles", legacy, "agent");
  if (!named && override && !inherited && resolve(override) !== agent) {
    return resolve(override, "sessions");
  }

  if (env.XDG_DATA_HOME && (process.platform === "linux" || process.platform === "darwin")) {
    const migrated = join(env.XDG_DATA_HOME, "omp", ...suffix);
    if (existsSync(migrated)) return join(migrated, "sessions");
  }
  return join(agent, "sessions");
}

function invalidRoot(): never {
  throw new InputError("Specify a readable OMP session directory or .jsonl file with --sessions.");
}

export async function discover(sessions: string | undefined, exclude: readonly string[]): Promise<Discovery> {
  const ignored = new Set(exclude);
  for (const name of ignored) {
    const parts = name.split("/");
    if (/^[A-Za-z]:|[\\*?\0]/.test(name) || parts.length > 2 ||
        parts.some(part => !part || part === "." || part === "..")) {
      throw new InputError("Use an exact root-relative project or file name with --exclude.");
    }
  }

  if (sessions === "") invalidRoot();
  const root = resolve(sessions ?? defaultRoot());
  const info = await lstat(root).catch(invalidRoot);
  const result: Discovery = { files: [], excluded: 0, unreadableDirectories: 0 };

  function skip(relative: string): boolean {
    if (!ignored.delete(relative)) return false;
    result.excluded++;
    return true;
  }

  function finish(): Discovery {
    if (ignored.size > 0) {
      throw new InputError("An --exclude name did not match. No session files read. Check spelling and case.");
    }
    return result;
  }

  if (info.isFile() && root.endsWith(".jsonl")) {
    const relative = basename(root);
    if (!skip(relative)) {
      await access(root, constants.R_OK).catch(invalidRoot);
      result.files.push({ path: root, relative });
    }
    return finish();
  }
  if (!info.isDirectory()) invalidRoot();

  function collect(entries: Dirent[], prefix: string) {
    for (const entry of entries) {
      if (!entry.isFile() || !entry.name.endsWith(".jsonl")) continue;
      const relative = prefix + entry.name;
      if (!skip(relative)) result.files.push({ path: join(root, relative), relative });
    }
  }

  const entries = await readdir(root, { withFileTypes: true }).catch(invalidRoot);
  collect(entries, "");
  // A sibling foo.jsonl makes foo/ an artifact and child-session directory.
  const siblings = new Set(entries.filter(entry => entry.isFile()).map(entry => entry.name));
  for (const entry of entries) {
    if (!entry.isDirectory() || siblings.has(entry.name + ".jsonl") || skip(entry.name)) continue;
    const children = await readdir(join(root, entry.name), { withFileTypes: true }).catch(() => null);
    if (children) collect(children, entry.name + "/");
    else result.unreadableDirectories++;
  }
  result.files.sort((a, b) => a.relative < b.relative ? -1 : a.relative > b.relative ? 1 : 0);
  return finish();
}
