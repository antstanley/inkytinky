# inkling-research-graph Specifications

Canonical design specifications, engineering guidelines, design policy, and JSON Schema contracts for the `inkling-research-graph` two-tier research portal.

## Global specifications (repo-wide)

Cross-cutting standards that apply to every Rust crate, TypeScript package, and CDK stack in this repository:

| Document | Topic |
|---|---|
| [architecture-principles.md](architecture-principles.md) | Two-tier hexagonal architecture, single CloudFront topology, workspace layout, inward dependency graph, cross-cutting conventions, stack baseline |
| [development-guidelines.md](development-guidelines.md) | Tiger Style discipline, Rust and TypeScript conventions, jujutsu (`jj`) workflow, AI-agent rules, definition of done |
| [design-guidelines.md](design-guidelines.md) | Warm editorial visual foundations evolved from `graph/explorer.template`, interaction conventions, WCAG 2.2 Level AA target, motion policy, design definition of done |
| [canonical-types.schema.json](canonical-types.schema.json) | Repo-wide Draft 2020-12 JSON Schema primitives (`NonEmptyString`, `Timestamp`, `Url`, `BundleKey`, `RelativePath`, `ContentHash`, `Bytes`, `Seconds`, `ErrorCode`, `ErrorEnvelope`) |

## Per-package specifications

| Package | Index | Overview |
|---|---|---|
| `portal` (SvelteKit 3 SPA, Rust Lambda API, S3-driven `okf-search` Indexer, AWS CDK) | [portal/README.md](portal/README.md) | [portal/specs/00-overview.md](portal/specs/00-overview.md) |

## Change specs

Pending change specs live in [`.specs/changes/`](changes/). Merged change specs are archived as dated history under `.specs/changes/merged/`.

| Change spec | Status | Target | Summary |
|---|---|---|---|
| [2026-12-10-projects_explorer_and_assessment_pipeline.md](changes/2026-12-10-projects_explorer_and_assessment_pipeline.md) | Implemented | `portal` | Projects directory, DynamoDB index, public forge submissions, two-stage no-LLM verifier + `nanus` Lambda container microVM assessor, daily change watcher, and Home ecosystem matrix dashboard |
