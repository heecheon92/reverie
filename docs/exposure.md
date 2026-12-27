# Context exposure reference

`reverie exposure` estimates which stored content later requests carried, and for how long. It replays each selected journal offline and prints an estimate. It observes nothing at runtime.

```sh
reverie exposure --sessions /path/to/session.jsonl
reverie exposure --last 7d --json
```

It accepts `--sessions`, `--exclude`, `--last`, `--json` and `--show-sources`, with the same meaning as in [reflect](observe.md#what-enters-a-report). The library entry points are `exposure(&ExposureOptions)` and `format_exposure(&report)` in [src/exposure.rs](../src/exposure.rs) and [src/format/exposure.rs](../src/format/exposure.rs).

## What it measures

For one element, exposure is the sum of its size in every counted request that carried it.

- **Unit.** UTF-8 bytes × requests. JSON names it `utf8ByteRequests`.
- **Element.** One journal entry's content of one kind. An assistant message can yield up to three: its text, its tool calls (names plus arguments JSON) and its reasoning.
- **Evidence.** A session alias and a physical line, such as `S1:42`, as in reflect.

An invented example: a 2,000-byte result carried by 300 requests has an exposure of 600,000. A 100,000-byte result that left context after 4 requests has 400,000. The small one ranks higher.

Exposure is accumulated presence. It is not cost, waste, attention, usefulness or a possible saving. Reverie does not convert bytes to tokens and does not split reported tokens across elements.

## Sources

Every element has a source from a fixed list. No text from the trace becomes a label.

| `category` | Covers |
| --- | --- |
| `user` | User messages, commands or code the user ran with their output, and mentioned files |
| `assistant` | Assistant text |
| `toolCalls` | Tool names and arguments JSON |
| `toolResult` | Tool results, with a `tool` name. Known OMP tools keep their name. Anything else is `other` |
| `injected` | Notes that OMP or an extension added. Notes OMP marks as excluded from context are skipped |
| `summary` | Compaction and branch summaries |
| `reasoning` | Stored reasoning. Size unknown, because the record can be only a digest of what is sent back |
| `images` | Images. Size unknown |

Reasoning and images have no usable size. Their appearances are counted and their exposure is `null` in JSON and `unknown` in text. It is never zero. The same holds for a record whose text content is missing.

## Which requests count

Only main requests (assistant messages) inside the window are in scope. Side requests (`model_usage`) never count. A request copied into a fork is in scope once.

| `requests` field | Meaning |
| --- | --- |
| `counted` | The replay estimated this request's context |
| `unconfirmed` | The provider reported no context size, so it is not established that the request was submitted. This covers most failed and aborted calls. An aborted call that did report usage counts |
| `unreadableCompaction` | The latest compaction was stored in a form that only one provider can replay through an OpenAI Responses API, and this request used another provider or another API. OMP then falls back to older history. Replay does not follow that, so these requests are left out instead of guessed |

The three add up to reflect's main request count for the same selection and window.

## How replay works

Every entry names its parent. A request's context is the chain of ancestors above it. A request does not carry its own answer, which starts counting with the next request.

| Record | Effect on context |
| --- | --- |
| `compaction` | Everything before the kept entries is replaced by the summary. The summary is a new element. Nothing is attributed back to the originals |
| `reset_boundary` (`/clear`) | Context becomes empty |
| `custom` entry of type `shake-delta-v1` | A recorded trim. Earlier elements shrink or disappear from then on |
| Failed or aborted assistant turn | Its content and the results of its tool calls are dropped, as OMP does |
| Rewind report directly after a branch summary | Replaces that summary |

- **Windows.** `--last` counts only requests inside the window. Earlier content still in context is included.
- **Old journals.** A journal without parent links is treated as one chain.
- **Forks.** New requests in a fork add exposure to the original element, matched by entry ID and timestamp. The element is reported at the first scanned file that exposed it. A fork that declares `inheritedThroughEntryId` leaves the copied requests out even when the parent file is not selected.

### Cost of the replay

Each file gets one depth-first walk of the entry tree, with an undo record per step. A running counter holds the number of counted requests so far. An element is charged (counter difference × size) only when it enters context, leaves it or changes size. Unchanged context costs nothing per request.

Time is roughly proportional to the number of entries plus the number of context changes. A compaction costs what it removes and what it keeps. [The tests](../tests/exposure.rs) compare this walk with a slow reference that rebuilds each request from scratch, on random invented trees.

## Reading the report

The text report has a table by source, the ten highest elements, a check line and coverage notes. The numbers below are invented.

```text
By source · share of measured exposure, not of all model input
  Source          Elements  Initial size  Avg requests  Exposure  Share
  read results          96        1.6 MB          61.4  100.0 MB  50.0%
  bash results         120      700.0 KB          70.2   50.0 MB  25.0%
  Tool calls           380      240.0 KB          85.0   20.0 MB  10.0%
  Assistant text       300      200.0 KB          80.3   16.0 MB   8.0%
  User messages         40       90.0 KB         150.5   14.0 MB   7.0%
  Reasoning            210       unknown          80.1   unknown      –

Highest exposure · session:line · smaller after OMP trims an element
  Evidence        Source  Initial size  Requests   Exposure
  S3:214    read results       48.0 KB       310    14.9 MB
  S1:57     bash results    ≥ 500.0 KB        12   ≥ 6.0 MB
  S3:40     bash results      120.0 KB        90     4.1 MB

Check against reported tokens
  92.5% of 400 requests are within 20% of their model's usual bytes per token
  This tests request totals. It cannot confirm a single element.
```

- **Share** is a percentage of total measured exposure. It is not a share of all model input, because instructions, tool definitions and unmeasured elements are outside the total.
- **Avg requests** is appearances divided by elements for that source.
- **Sizes** use decimal units, so 1 KB is 1,000 bytes.
- **`≥`** (`partial: true` in JSON) means the journal is known to hold less than the model received. The value is a minimum.
- In the last element row, exposure is below size × requests because OMP trimmed the element while it was in context.

JSON (`schemaVersion: 1`, `method: "sessionReplay"`, `estimatorVersion: 2`) lists every element that at least one counted request carried, highest first.

| Field | Meaning |
| --- | --- |
| `estimatorVersion` | Changes when the same journal could give different numbers. Compare reports only within one version |
| `totalByteRequests` | Sum over measured elements. The denominator for shares |
| `bySource[]` | `category`, optional `tool`, `elements`, `unmeasured`, `initialBytes`, `appearances`, `byteRequests` |
| `elements[]` | `session`, `line`, `category`, optional `tool`, `initialBytes`, `appearances`, `byteRequests`, and `partial` when true |
| `initialBytes` | Size when the element entered context |
| `byteRequests` | Size at each appearance, summed. Later trimming is included, so it can be lower than `initialBytes` × `appearances` |
| `agreement` | The check below, or `null` |
| `diagnostics` | `malformed`, `oversized`, `brokenParents`, `unsupportedEdits`, `undatedRequests`, `partialElements` |

`scan` and the optional `sources` map work as in reflect. `scan.sessions` counts files with at least one counted request. Model names never appear in either format.

## Built-in accuracy check

The `agreement` field tests whether the replay drifts from what providers reported.

1. Take counted requests where OMP recorded a `contextSnapshot`. Conversation tokens are `promptTokens` minus `nonMessageTokens`. The second number is OMP's own estimate of instructions and tools.
2. For each model with at least 20 such requests, compute estimated bytes per conversation token for every request.
3. Report how many requests are within 20% of their model's median, including exactly 20%. The median is the nearest-rank P50, as in reflect.

Bytes per token differ a lot between models, so each request is judged only against its own model.

| It can | It cannot |
| --- | --- |
| Detect a replay that drifts from reality, for example a missed trim | Detect a constant bias, such as content that is always left out |
| | Confirm any single element |
| | Separate replay errors from spread caused by unmeasured reasoning and images |

`agreement` is `null` when no model has 20 usable requests.

## What is not included

Not measured at all:

- System instructions and tool definitions.
- Wrappers OMP or the provider add around content.
- Reasoning and image sizes.
- Context changes that leave no record, such as those made by extensions or on the provider's side.
- Notebook notes that OMP renders into context.

Known errors in what is measured:

| Case | Effect |
| --- | --- |
| Content clipped on save (over 500,000 characters) | Only the stored part has a size. Marked partial |
| Tool result pruned in place before saving | Only the notice remains. Marked partial |
| Encrypted provider summary | Only the kept messages inside it have a size. Marked partial |
| Partial text trims | Offsets are UTF-16 units, so the new size is exact only for ASCII |
| Entry written while a request was already running, such as a queued message | Counted from that request, though it was sent with the next |
| Edits Reverie does not know or cannot match to the right kind of content | Ignored and counted in coverage as context edits not understood |
| Tool call without a result on the same branch | Counted, although OMP leaves it out |
| Tool call ID used again on another branch | A trim or a dropped turn can affect the wrong call |
| Several trims of the same content | Applied in recorded order without checking OMP's digests or positions, so the size can differ |
| Image-only content replaced by a notice | The notice is not counted |
| OMP's experimental context rollover | Prompts it keeps outside the recorded tail are missing |
| Entry whose parent is missing | Its chain starts from nothing. Counted in coverage |

## What to do with a high element

1. Open the evidence line locally. Use `--show-sources` to map the alias to a file.
2. Ask whether later work still needed the content. An element may be essential.
3. If it was not needed, consider a narrower output, a summary, a subagent or an earlier compaction.
4. Test one change and compare outcomes, following [reading a change](observe.md#reading-a-change).

High exposure alone justifies none of these steps.

## Future validation

Not built. An optional OMP extension could observe the runtime context (`context` events) or the outgoing payload (`before_provider_request`) and record metadata only. Whether these events cover every request must be verified first. Any new collection is a separate, opt-in [decision](decisions.md#implementation-choices-for-observe).

The report already carries the method, the estimator version, per-element evidence and counts, so observed records could be compared with it. Useful measures would be:

- Matched requests and matched elements.
- Appearance count error.
- Exposure error by source, as (estimate − observed) / observed, with sources where observed is zero listed separately.
- Elements wrongly included and wrongly omitted.
- Ranking agreement.

Correlating payload blocks with journal entries is unsolved. Do not assume they map one to one.
