#!/usr/bin/env node
import { parseArgs } from "node:util";
import { formatReport, InputError, reflect } from "./index.js";

const help = `Reverie · Observe Oh My Pi sessions locally

Usage: reverie reflect [options]

  --sessions PATH         OMP directory or one .jsonl file (default: active OMP data root)
  --exclude NAME          Skip a relative file or project directory, repeatable
  --last 7d               Rolling event window in days or hours (default: all dates)
  --large-output-bytes N  Minimum inline text size in bytes (default: 16384)
  --json                  Print complete structured evidence
  --show-sources          Include private source filenames
  -h, --help              Show this help

Reads local files only. No model calls, telemetry or configuration changes.`;

async function main([command, ...args]: string[]) {
  if (!command || command === "--help" || command === "-h") return console.log(help);
  if (command !== "reflect") throw new InputError("Expected 'reflect'. See reverie --help.");
  let values;
  try {
    const parsed = parseArgs({
      args, tokens: true,
      options: {
        sessions: { type: "string" },
        exclude: { type: "string", multiple: true },
        last: { type: "string" },
        "large-output-bytes": { type: "string" },
        json: { type: "boolean" },
        "show-sources": { type: "boolean" },
        help: { type: "boolean", short: "h" },
      },
    });
    const names = parsed.tokens.flatMap(t => t.kind === "option" && t.name !== "exclude" ? [t.name] : []);
    if (new Set(names).size !== names.length) throw new InputError();
    values = parsed.values;
  } catch {
    throw new InputError("Invalid options. See reverie reflect --help.");
  }
  if (values.help) return console.log(help);
  const threshold = values["large-output-bytes"];
  const report = await reflect({
    sessions: values.sessions, exclude: values.exclude, last: values.last,
    largeOutputBytes: threshold === undefined ? undefined : Number(threshold),
    showSources: values["show-sources"],
  });
  console.log(values.json ? JSON.stringify(report, null, 2) : formatReport(report));
  const { scan, diagnostics } = report;
  if ((scan.files || scan.unreadableDirectories) &&
      diagnostics.rejectedFiles + diagnostics.unreadableFiles === scan.files) process.exitCode = 1;
}

main(process.argv.slice(2)).catch(error => {
  const known = error instanceof InputError;
  console.error("reverie: " + (known ? error.message : "Analysis failed. Check input format and file access."));
  process.exitCode = known ? 2 : 1;
});
