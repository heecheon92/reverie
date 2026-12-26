import { createHash } from "node:crypto";
import { constants } from "node:fs";
import { open } from "node:fs/promises";

type Fields = Record<string, unknown>;
function fields(value: unknown): value is Fields {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function identifier(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

export const tokenFields = ["input", "output", "cacheRead", "cacheWrite", "totalTokens"] as const;
export type TokenField = (typeof tokenFields)[number];
type Tokens = Partial<Record<TokenField, number>>;

function tokens(raw: unknown): Tokens {
  const usage: Tokens = {};
  if (fields(raw)) {
    for (const key of tokenFields) {
      const n = raw[key];
      if (typeof n === "number" && Number.isSafeInteger(n) && n >= 0) usage[key] = n;
    }
  }
  return usage;
}

export type Call = { id: string; name: string; key?: string };
type Outcome = "error" | "success" | "timeout" | "unknown";
type Observation =
  | { kind: "assistant"; calls: Call[]; usage: Tokens }
  | { kind: "auxiliary"; usage: Tokens }
  | { kind: "result"; id: string; name: string; bytes: number | null; outcome: Outcome }
  | { kind: "other" };

export type Event = Observation & { line: number; time: number | null };

export interface Session {
  events: Event[];
  malformed: number;
  oversized: number;
  parent: boolean;
  inherited: number;
}

// Keep comparison keys short and ephemeral. Do not retain command lines or paths.
function comparisonKey(name: string, args: unknown): string | undefined {
  if (!fields(args)) return;
  let parts;
  if (name === "read" && identifier(args.path)) {
    // A different selector, offset or limit is a different request.
    if (/^[a-z][\w+.-]*:\/\//i.test(String(args.path))) return;
    if (Object.values(args).some(value => typeof value === "object" && value !== null)) return;
    parts = Object.entries(args).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
  } else if (name === "bash" && identifier(args.command)) {
    if (args.cwd !== undefined && typeof args.cwd !== "string") return;
    parts = [args.command, args.cwd];
  } else {
    return;
  }
  return createHash("sha256").update(JSON.stringify(parts)).digest("hex");
}

function inlineBytes(content: unknown): number | null {
  if (!Array.isArray(content)) return null;
  let bytes: number | null = null;
  for (const block of content) {
    if (fields(block) && block.type === "text" && typeof block.text === "string") {
      bytes = (bytes ?? 0) + Buffer.byteLength(block.text);
    }
  }
  return bytes;
}

function outcome(message: Fields): Outcome {
  const details = fields(message.details) ? message.details : {};
  if (message.toolName === "bash") {
    if (details.timedOut === true) return "timeout";
    if (Number.isInteger(details.exitCode) && details.exitCode !== 0) return "error";
  }
  if (message.isError === true) return "error";
  if (message.isError === false) return "success";
  return "unknown";
}

function observe(entry: Fields, session: Session): Observation | undefined {
  if (entry.type === "model_usage") return { kind: "auxiliary", usage: tokens(entry.usage) };
  if (entry.type !== "message") return;
  const message = entry.message;
  if (!fields(message) || !identifier(message.role)) {
    session.malformed++;
    return;
  }
  if (message.role === "assistant") {
    const calls: Call[] = [];
    if (!Array.isArray(message.content)) session.malformed++;
    else for (const block of message.content) {
      if (!fields(block) || block.type !== "toolCall") continue;
      const id = identifier(block.id);
      const name = identifier(block.name);
      if (id && name) calls.push({ id, name, key: comparisonKey(name, block.arguments) });
      else session.malformed++;
    }
    return { kind: "assistant", calls, usage: tokens(message.usage) };
  }
  if (message.role === "toolResult") {
    const id = identifier(message.toolCallId);
    const name = identifier(message.toolName);
    if (id && name) {
      return { kind: "result", id, name, bytes: inlineBytes(message.content), outcome: outcome(message) };
    }
    session.malformed++;
    return;
  }
  return { kind: "other" };
}

function timestamp(entry: Fields): number | null {
  const raw = entry.timestamp ?? (fields(entry.message) ? entry.message.timestamp : undefined);
  const time = typeof raw === "number" ? raw :
    typeof raw === "string" && /^\d{4}-\d\d-\d\dT.*(Z|[+-]\d\d:\d\d)$/.test(raw)
      ? Date.parse(raw) : NaN;
  return Number.isFinite(new Date(time).getTime()) ? time : null;
}

// Bound memory even when a corrupt file has no newlines. Keep physical line numbers.
const maxLineBytes = 16 * 1024 * 1024;
async function* lines(path: string): AsyncGenerator<Buffer | null> {
  const handle = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW);
  const stream = handle.createReadStream();
  let parts: Buffer[] = [];
  let size = 0;
  for await (const chunk of stream as AsyncIterable<Buffer>) {
    let start = 0;
    while (start < chunk.length) {
      const end = chunk.indexOf(10, start);
      const part = chunk.subarray(start, end === -1 ? undefined : end);
      size += part.length;
      if (size <= maxLineBytes) parts.push(part);
      if (end === -1) break;
      yield size <= maxLineBytes ? Buffer.concat(parts, size) : null;
      parts = [];
      size = 0;
      start = end + 1;
    }
  }
  if (size) yield size <= maxLineBytes ? Buffer.concat(parts, size) : null;
}

export async function readSession(path: string): Promise<Session | undefined> {
  const session: Session = { events: [], malformed: 0, oversized: 0, parent: false, inherited: 0 };
  const decoder = new TextDecoder("utf-8", { fatal: true });
  let header = false;
  let inheritedThrough: string | undefined;
  let line = 0;
  for await (const bytes of lines(path)) {
    line++;
    if (bytes === null) {
      if (!header) return;
      session.oversized++;
      continue;
    }
    let entry: unknown;
    try {
      const text = decoder.decode(bytes).trim();
      if (!text) continue;
      entry = JSON.parse(text);
    } catch {
      if (!header) return;
      session.malformed++;
      continue;
    }
    if (!fields(entry) || !identifier(entry.type)) {
      if (!header) return;
      session.malformed++;
      continue;
    }
    if (!header) {
      if (line === 1 && entry.type === "title" && entry.v === 1) continue;
      if (entry.type !== "session" || !identifier(entry.id)) return;
      const version = entry.version;
      if (version !== undefined && version !== 1 && version !== 2 && version !== 3) return;
      header = true;
      session.parent = !!identifier(entry.parentSession);
      inheritedThrough = identifier(entry.inheritedThroughEntryId);
      continue;
    }
    if (entry.type === "session") return; // Concatenated files have ambiguous ownership.
    if (inheritedThrough) {
      session.inherited++;
      if (entry.id === inheritedThrough) inheritedThrough = undefined;
      continue;
    }
    const event = observe(entry, session);
    if (event) session.events.push({ ...event, line, time: timestamp(entry) });
  }
  return header && !inheritedThrough ? session : undefined;
}
