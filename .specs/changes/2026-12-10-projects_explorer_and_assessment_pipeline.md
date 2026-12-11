# Change: Inkling Projects Explorer, Assessment Pipeline, and Ecosystem Matrix Dashboard

**Status:** Implemented · **Date:** 2026-12-10 · **Owner:** Ant Stanley · **Target:** portal

Evolve `inkytinky` from a read-only research corpus browser into an Inkling 2 Mini ecosystem explorer by adding a DynamoDB-indexed project directory, public repository submission for GitHub/GitLab/Bitbucket/Tangled repositories, a two-stage event-driven assessment pipeline (a lightweight no-LLM verification and hygiene Lambda gating an arm64 AWS Lambda container microVM running `git` and `nanus` to generate OKF v0.2 project pages into S3 `corpus/notes/projects/<slug>.md`), a daily change-watcher Lambda, dedicated `/projects`, `/projects/new`, and `/projects/[slug]` views, and an interactive Home-page ecosystem matrix dashboard filterable by hardware architecture.

---

## Motivation

`inkytinky` currently serves the OKF v0.2 research corpus behind Inkling 2 Mini, but external implementations, inference engines, quantization kernels, and KV-cache experiments across the Inkling 2 Mini ecosystem are scattered across GitHub, GitLab, Bitbucket, and Tangled with no structured index or cross-reference back into the research corpus. Researchers and systems engineers cannot submit a repository for automated technical assessment, compare which projects implement which techniques or cite which research notes, or filter implementations by target compute architecture (such as CUDA, Metal, or CPU).

Adding a DynamoDB project index, an automated two-stage `nanus` assessment pipeline that writes OKF v0.2 project pages directly into S3 `corpus/notes/projects/` (reusing the existing EventBridge → SQS FIFO → `indexer-lambda` and `okf-search-wasm` stack), and a Home-page ecosystem matrix dashboard turns the portal into a live map of Inkling 2 Mini projects tightly linked to the underlying research graph while gating LLM execution behind a cheap, deterministic non-LLM verification Lambda.

---

## Affected spec pages

| Canonical page | Nature of change |
|---|---|
| [`.specs/architecture-principles.md`](../architecture-principles.md) | Extend hexagonal architecture, repo layout, dependency graph, and sanctioned stack with DynamoDB, SQS project pipelines, `project-verifier-lambda`, `project-assessor-lambda` (`nanus` container microVM), and `project-watcher-lambda` |
| [`.specs/portal/specs/00-overview.md`](../portal/specs/00-overview.md) | Update goals, non-goals, system shape diagram, detail-pages index, and scope summary to include the Projects Explorer, DynamoDB index, and two-stage assessment pipeline |
| [`.specs/portal/specs/01-domain-model.md`](../portal/specs/01-domain-model.md) | Add DynamoDB single-table key scheme, `notes/projects/<slug>.md` corpus path convention, project/matrix/pipeline entities, relationships, lifecycles, and query patterns |
| [`.specs/portal/specs/02-cloud-topology-and-iac.md`](../portal/specs/02-cloud-topology-and-iac.md) | Add `ProjectsConstruct` (DynamoDB table, verify/assess SQS queues + DLQs, container image Lambda, daily EventBridge rule), `/projects/*` SPA rewrite rule, and least-privilege IAM rows |
| [`.specs/portal/specs/03-api-service.md`](../portal/specs/03-api-service.md) | Add project read, matrix, and public submission routes (`/api/v1/projects*`), DynamoDB rate limiting and deduplication, and new API environment variables |
| [`.specs/portal/specs/04-index-rebuilder.md`](../portal/specs/04-index-rebuilder.md) | Admit `notes/projects/` in `CorpusIndexScope` (`config/index-scope.json`) so newly assessed OKF v0.2 project pages index automatically |
| [`.specs/portal/specs/05-web-spa.md`](../portal/specs/05-web-spa.md) | Add `/projects`, `/projects/new`, and `/projects/[slug]` routes, Home-page ecosystem matrix dashboard, and new client API/component modules |
| [`.specs/portal/specs/06-development.md`](../portal/specs/06-development.md) | Add concrete project, rate-limit, verifier, microVM assessor, and matrix limits; extend security boundary test matrix and verification gates |
| [`.specs/portal/specs/07-design-guide.md`](../portal/specs/07-design-guide.md) | Add Home ecosystem matrix dashboard, `/projects`, `/projects/new`, and `/projects/[slug]` surface guidance and header navigation link |
| [`.specs/portal/specs/canonical-types.schema.json`](../portal/specs/canonical-types.schema.json) | Add 20 new `$defs` for project records, forge/architecture/status enums, matrix payloads, API DTOs, SQS messages, and `nanus` assessment output |
| Adds `.specs/portal/specs/08-project-assessment-pipeline.md` | New canonical page specifying DynamoDB table design, Stage-1 no-LLM URL/hygiene verifier, Stage-2 `nanus` Lambda container microVM assessor, OKF v0.2 project page contract, and Stage-3 daily change watcher |

---

## Proposed changes

### `.specs/architecture-principles.md` → Two-tier hexagonal architecture → What goes where (Modify)

> Append the following rows to the `What goes where` table:
>
> | Concern | Layer | Rules |
> |---|---|---|
> | Project index persistence, atomic deduplication, rate-limit counters, SQS project dispatch | Driven adapter (`portal-aws`) | Implements `ProjectStore` and `ProjectQueue` port traits over `aws-sdk-dynamodb` and `aws-sdk-sqs`; translates AWS errors into `CoreError` |
> | Public project API (`GET /api/v1/projects*`, `POST /api/v1/projects`) | Driving adapter (`api-lambda`) | Validates allowlisted forge URLs, enforces DynamoDB submission rate limits and uniqueness locks, enqueues preflight verification jobs; never invokes LLMs directly |
> | Stage-1 repository URL verification & hygiene gate (no LLM) | Driving adapter (`project-verifier-lambda`) | Thin Rust `provided.al2023` Lambda consuming `inkling-project-verify`; verifies public git reachability, remote `HEAD` SHA, SSRF safety, and repo hygiene bounds before enqueueing LLM assessment |
> | Stage-2 code assessment microVM running `git` + `nanus` | Isolated compute (`services/project-assessor`) | Arm64 AWS Lambda container image with ephemeral `/tmp` workspace; clones verified commit shallowly, runs `nanus` against repository code and the corpus catalog, validates OKF v0.2 output, writes `corpus/notes/projects/<slug>.md` to S3, and updates DynamoDB |
> | Stage-3 daily upstream change watcher | Driving adapter (`project-watcher-lambda`) | Thin Rust `provided.al2023` Lambda triggered daily by EventBridge; queries active projects from DynamoDB and enqueues `daily_refresh` checks to `inkling-project-verify` |

### `.specs/architecture-principles.md` → Repository layout → Package roles (Add)

> - **`crates/project-verifier-lambda`** — Driving SQS adapter compiled for `aarch64-unknown-linux-gnu` (`provided.al2023`). Performs non-LLM forge reachability, SSRF, `HEAD` commit diffing, and repo hygiene checks before forwarding eligible jobs to the assessment queue.
> - **`crates/project-watcher-lambda`** — Driving EventBridge schedule adapter compiled for `aarch64-unknown-linux-gnu` (`provided.al2023`). Sweeps tracked DynamoDB projects daily and enqueues `daily_refresh` verification messages.
> - **`services/project-assessor`** — Arm64 AWS Lambda container image bundling `git`, `okf-search` validation tooling, and the `nanus` agent (`https://github.com/antstanley/nanus`). Runs inside an isolated Lambda Firecracker microVM per job, assesses cloned code against the Inkling corpus, emits OKF v0.2 Markdown to S3 `corpus/notes/projects/<slug>.md`, and updates DynamoDB.

### `.specs/architecture-principles.md` → Dependency graph (Modify)

> Extend the inward dependency rules:
>
> - `portal-core` adds pure-Rust forge URL canonicalization (`github`, `gitlab`, `bitbucket`, `tangled`), `ProjectSlug` derivation, matrix aggregation, and port traits (`ProjectStore`, `ProjectQueue`, `RepoInspector`) with zero AWS SDK or HTTP runtime imports.
> - `portal-aws` additionally depends on `aws-sdk-dynamodb` and `aws-sdk-sqs`.
> - `project-verifier-lambda` and `project-watcher-lambda` are composition roots wiring `portal-aws` adapters into `portal-core`.
> - `services/project-assessor` runs out-of-process inside its own Lambda container image and communicates with the portal exclusively through typed JSON SQS messages, DynamoDB items, and S3 `corpus/notes/projects/<slug>.md` objects conforming to `canonical-types.schema.json`.

### `.specs/architecture-principles.md` → Sanctioned stack (Modify)

> Append the following rows to the sanctioned stack table:
>
> | Area | Choice | Scope | Rationale |
> |---|---|---|---|
> | Project metadata index | Amazon DynamoDB (single-table, `PAY_PER_REQUEST`, PITR in `prod`) | `infra`, `portal-aws` | Serverless low-latency project directory, atomic URL deduplication via transactions, and TTL-backed submission rate-limit counters with zero idle cost |
> | Project assessment agent | `nanus` (`https://github.com/antstanley/nanus`) inside arm64 AWS Lambda container image | `services/project-assessor`, `infra` | Isolated Firecracker microVM per repository with up to `4 GiB` `/tmp` workspace, bounded concurrency, and zero persistent host state |
> | AWS SDK additions | `aws-sdk-dynamodb`, `aws-sdk-sqs` | `portal-aws` | Official strongly typed async Rust AWS SDK adapters for DynamoDB and SQS |

---

### `.specs/portal/specs/00-overview.md` → Goals (Add)

> 6. **Inkling 2 Mini project directory and ecosystem matrix.** Maintain a DynamoDB-indexed catalog of Inkling 2 Mini related repositories across GitHub, GitLab, Bitbucket, and Tangled, surfaced on `/projects`, per-project pages (`/projects/[slug]`), and an interactive Home-page matrix comparing projects against techniques, features, methods, and corpus research with architecture filtering.
> 7. **Two-stage automated project assessment with `nanus`.** Accept public repository submissions via `/projects/new`, gate LLM spend behind a fast non-LLM verification and hygiene Lambda, then run `nanus` inside an isolated arm64 AWS Lambda container microVM to generate OKF v0.2 project pages under S3 `corpus/notes/projects/<slug>.md` (automatically indexed by `indexer-lambda`) and refresh changed projects daily.

### `.specs/portal/specs/00-overview.md` → Non-goals (Modify)

> Replace the second bullet ("User authentication, accounts, personal annotations, or write/upload endpoints in the public Rust API...") with:
>
> - User accounts, login sessions, personal annotations, or direct raw-Markdown upload endpoints in the public Rust API (corpus writes happen exclusively via authenticated IAM sync scripts or the isolated `project-assessor-lambda` after Stage-1 URL verification; public API writes are restricted strictly to rate-limited repository URL submissions on `POST /api/v1/projects`).

### `.specs/portal/specs/00-overview.md` → System shape (Modify)

> Extend the system shape diagram and bullets to show:
>
> ```
>   [POST /api/v1/projects] ──► api-lambda ──► DynamoDB (inkling-projects)
>                                    │               ▲        ▲
>                                    ▼               │        │
>                         SQS: project-verify ◄──────┼────────┼── EventBridge Daily Cron
>                                    │               │        │   (project-watcher-lambda)
>                                    ▼               │        │
>                      project-verifier-lambda ──────┘        │
>                      (Rust, NO LLM: URL, SSRF,              │
>                       HEAD SHA diff, dedup lease,           │
>                       repo hygiene)                         │
>                                    │ (verified, leased,     │
>                                    │  & changed)            │
>                                    ▼                        │
>                         SQS FIFO: project-assess.fifo       │
>                                    │ (MessageGroupId: slug, │
>                                    │  batchSize: 1,         │
>                                    │  bounded concurrency)  │
>                                    ▼                        │
>                      project-assessor-lambda ───────────────┘
>                      (arm64 Lambda Container MicroVM:
>                       git shallow clone + configurable nanus)
>                                    │
>                                    ▼ PutObject corpus/notes/projects/<slug>.md
>                         S3 CorpusDataBucket ──► EventBridge -> SQS FIFO -> indexer-lambda
> ```

### `.specs/portal/specs/00-overview.md` → Detail pages (Add)

> Append row to the detail-pages table:
>
> | Page | Topic |
> |---|---|
> | [08-project-assessment-pipeline.md](08-project-assessment-pipeline.md) | DynamoDB project index schema, Stage-1 no-LLM verifier, Stage-2 `nanus` Lambda microVM assessor, OKF v0.2 project page contract, daily change watcher |

### `.specs/portal/specs/00-overview.md` → Scope summary (Add)

> Append rows to the scope summary table:
>
> | Area | Designed capability | Branch status |
> |---|---|---|
> | Project index & API | DynamoDB single-table index, `GET /api/v1/projects`, `GET /api/v1/projects/matrix`, `GET /api/v1/projects/{slug}`, rate-limited `POST /api/v1/projects` | Specified in change spec |
> | Two-stage assessment & watcher | Stage-1 non-LLM verifier Lambda, Stage-2 arm64 container microVM running `git` + `nanus` -> S3 `corpus/notes/projects/<slug>.md`, daily EventBridge change watcher | Specified in change spec |
> | Projects UI & Home dashboard | Home ecosystem matrix with architecture filter, `/projects` directory, `/projects/new` submission form, `/projects/[slug]` description + OKF reader | Specified in change spec |

---

### `.specs/portal/specs/01-domain-model.md` → Path and key scheme (Add)

> ```
> Canonical ProjectSlug:     <forge>-<normalized-owner-path>-<repo>  e.g. github-antstanley-erisinky
> S3 Project Corpus Key:     corpus/notes/projects/<slug>.md         e.g. corpus/notes/projects/github-antstanley-erisinky.md
> DynamoDB Project Item:     pk = "PROJECT#<slug>",    sk = "METADATA"
> DynamoDB Repo Lock Item:   pk = "REPO#<canonical_repo_url>", sk = "UNIQUE"
> DynamoDB Run Audit Item:   pk = "ASSESSMENT#<slug>", sk = "RUN#<started_at>#<run_id>"
> DynamoDB Rate-Limit Item:  pk = "RATELIMIT#<scope>#<window>", sk = "SUBMISSIONS"
> DynamoDB GSI1 (Directory): gsi1_pk = "PROJECTS",     gsi1_sk = "<updated_at>#<slug>"
> DynamoDB GSI2 (Schedule):  gsi2_pk = "STATUS#<status>", gsi2_sk = "<last_checked_at>#<slug>"
> ```
>
> Validation invariants for project identifiers:
>
> - `ProjectSlug` matches `^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$` (lowercase ASCII alphanumeric and single hyphens; no dots, slashes, or uppercase characters) and is derived deterministically from `(forge, canonical_owner_path, repo_name)` with a stable 8-hex BLAKE3 suffix appended only if the normalized name exceeds `PROJECT_SLUG_BYTES_MAX`.
> - Supported forges are strictly `github` (`github.com`), `gitlab` (`gitlab.com`), `bitbucket` (`bitbucket.org`), and `tangled` (`tangled.org`, `tangled.sh`). Submitted URLs must use `https://`, carry zero userinfo/query/fragment components, and normalize to a single canonical HTTPS repository URL before deduplication.

### `.specs/portal/specs/01-domain-model.md` → Entities (Add)

> ### `ProjectForge`, `ProjectSlug`, `ProjectStatus`, `ProjectArchitecture`, `MatrixDimensionKind`, and `AssessmentTrigger`
>
> Core project enumerations and validated identifiers:
>
> - `ProjectForge` — enum: `"github"` | `"gitlab"` | `"bitbucket"` | `"tangled"`
> - `ProjectSlug` — deterministic URL-safe slug (`^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$`)
> - `ProjectStatus` — enum: `"queued"` | `"verifying"` | `"assessing"` | `"ready"` | `"rejected"` | `"failed"`
> - `ProjectArchitecture` — enum: `"cuda"` | `"metal"` | `"cpu"` | `"vulkan"` | `"webgpu"` | `"rocm"` | `"tpu"` | `"mlx"` | `"other"`
> - `MatrixDimensionKind` — enum: `"technique"` | `"feature"` | `"method"` | `"research"`
> - `AssessmentTrigger` — enum: `"submission"` | `"daily_refresh"` | `"manual"`
>
> ### `ProjectRecord` and `ProjectSummary`
>
> Canonical DynamoDB index record for one tracked Inkling 2 Mini project (`PROJECT#<slug>` / `METADATA`).
>
> `ProjectRecord` carries:
>
> - `slug` — `ProjectSlug`
> - `display_name` — `NonEmptyString` (initialized from `<owner>/<repo>` on submission; refined by `nanus` assessment)
> - `summary` — optional `NonEmptyString` (concise technical summary extracted by `nanus`)
> - `forge` — `ProjectForge`
> - `canonical_repo_url` — `Url` (normalized HTTPS forge URL without `.git` or trailing slash)
> - `clone_url` — `Url` (canonical HTTPS git clone endpoint used by verifier and assessor)
> - `default_branch` — optional `NonEmptyString`
> - `last_assessed_commit` — optional 40-char lowercase hex git commit SHA
> - `latest_seen_commit` — optional 40-char lowercase hex git commit SHA observed by Stage-1 verifier
> - `corpus_path` — optional `CorpusPath` (always `notes/projects/<slug>.md` once assessed)
> - `source_hash` — optional `ContentHash` (BLAKE3 digest of the generated OKF v0.2 project Markdown)
> - `status` — `ProjectStatus`
> - `status_reason` — optional `NonEmptyString` (human-readable rejection or failure diagnostic)
> - `assessment_lease_run_id` — optional `NonEmptyString` holding the active in-flight Stage-1/Stage-2 deduplication lease run ID
> - `assessment_lease_expires_at` — optional `Timestamp` after which a crashed microVM lease may be reclaimed
> - `architectures` — sorted deduplicated array of `ProjectArchitecture` (empty until assessed)
> - `techniques` — sorted deduplicated array of normalized canonical taxonomy IDs (`<= PROJECT_DIMENSION_ITEMS_MAX`)
> - `features` — sorted deduplicated array of normalized canonical taxonomy IDs (`<= PROJECT_DIMENSION_ITEMS_MAX`)
> - `methods` — sorted deduplicated array of normalized canonical taxonomy IDs (`<= PROJECT_DIMENSION_ITEMS_MAX`)
> - `research_refs` — sorted deduplicated array of `CorpusPath` references verified against the Inkling corpus (`<= PROJECT_RESEARCH_REFS_MAX`)
> - `primary_language` — optional `NonEmptyString`
> - `license` — optional `NonEmptyString`
> - `submitted_at` — `Timestamp`
> - `last_checked_at` — optional `Timestamp`
> - `last_assessed_at` — optional `Timestamp`
> - `updated_at` — `Timestamp`
> - `assessment_count` — unsigned integer count of completed assessments
>
> `ProjectSummary` is the compact projection of `ProjectRecord` returned in list and matrix endpoints (`slug`, `display_name`, `summary`, `forge`, `canonical_repo_url`, `corpus_path`, `status`, `architectures`, `techniques`, `features`, `methods`, `research_refs`, `primary_language`, `last_assessed_commit`, `last_assessed_at`, `updated_at`).
>
> ### `AssessmentRunSummary`
>
> Audit record of one Stage-1/Stage-2 verification or assessment execution stored under `ASSESSMENT#<slug>` / `RUN#<started_at>#<run_id>`. Carries `run_id`, `slug`, `trigger` (`AssessmentTrigger`), `status` (`ProjectStatus`), optional `commit_sha`, optional `duration_ms`, optional `error_code`, optional `message`, `started_at`, and optional `completed_at`.
>
> ### `SubmitProjectRequest` and `SubmitProjectResponse`
>
> Wire DTOs for `POST /api/v1/projects`.
>
> - `SubmitProjectRequest` carries `repo_url` (`Url`).
> - `SubmitProjectResponse` carries `project` (`ProjectRecord`) and `already_existed` (boolean; `false` on HTTP `202` new submissions).
>
> ### `ProjectListResponse` and `ProjectDetailResponse`
>
> Wire DTOs for `GET /api/v1/projects` and `GET /api/v1/projects/{slug}`.
>
> - `ProjectListResponse` carries `projects` (`ProjectSummary[]`), `total_count`, `architectures` (`ArchitectureCount[]`), and `generated_at` (`Timestamp`).
> - `ProjectDetailResponse` carries `project` (`ProjectRecord`) and `recent_runs` (`AssessmentRunSummary[]`, up to `PROJECT_RECENT_RUNS_MAX`).
>
> ### `MatrixDimension`, `MatrixCell`, `ArchitectureCount`, and `ProjectMatrixResponse`
>
> Wire DTOs for `GET /api/v1/projects/matrix`, driving the Home-page ecosystem comparison dashboard.
>
> - `ArchitectureCount` carries `architecture` (`ProjectArchitecture`) and `count` (unsigned integer).
> - `MatrixDimension` carries `id` (`<kind>:<normalized_key>`), `kind` (`MatrixDimensionKind`), `label` (`NonEmptyString`), optional `corpus_path` (`CorpusPath`, populated for `research` rows and for curated `technique`/`feature`/`method` terms mapped in `config/project-taxonomy.json`), and `project_count` (unsigned integer).
> - `MatrixCell` carries `project_slug` (`ProjectSlug`) and `dimension_id` (`NonEmptyString`).
> - `ProjectMatrixResponse` carries `projects` (`ProjectSummary[]`, status `"ready"` only), `architectures` (`ArchitectureCount[]`), `dimensions` (`MatrixDimension[]`, sorted by `project_count` descending then `label` ascending), `cells` (`MatrixCell[]`), `selected_architectures` (`ProjectArchitecture[]`), and `generated_at` (`Timestamp`).
>
> ### `TaxonomyTerm` and `ProjectTaxonomy`
>
> Versioned curated vocabulary stored in-repo at `config/project-taxonomy.json` (and synced to S3 `index-state/taxonomy.json`) used to normalize technique, feature, and method names emitted by `nanus` and link them directly back to their canonical OKF notes in the corpus.
>
> - `TaxonomyTerm` carries `id` (lowercase kebab-case key), `kind` (`"technique" | "feature" | "method"`), `label` (`NonEmptyString`), `aliases` (`NonEmptyString[]`), optional `corpus_path` (`CorpusPath`), and optional `description` (`NonEmptyString`).
> - `ProjectTaxonomy` carries `schema_version` (`1`), `terms` (`TaxonomyTerm[]`), and `updated_at` (`Timestamp`).
>
> ### `ProjectVerifyMessage`, `ProjectAssessMessage`, and `AssessmentOutput`
>
> Internal pipeline contracts bridging `api-lambda`, `project-watcher-lambda`, `project-verifier-lambda`, and `project-assessor-lambda`:
>
> - `ProjectVerifyMessage` — SQS payload for `inkling-project-verify`: `run_id`, `slug`, `canonical_repo_url`, `clone_url`, `forge`, `trigger` (`AssessmentTrigger`), `enqueued_at`.
> - `ProjectAssessMessage` — SQS payload for `inkling-project-assess`: `run_id`, `slug`, `canonical_repo_url`, `clone_url`, `forge`, `default_branch`, `commit_sha`, `trigger`, `enqueued_at`.
> - `AssessmentOutput` — Structured JSON sidecar produced by `nanus` alongside the OKF v0.2 Markdown body: `display_name`, `summary`, `architectures`, `techniques`, `features`, `methods`, `research_refs`, optional `primary_language`, optional `license`, `inkling_relevance` (`"high" | "medium" | "low"`).

### `.specs/portal/specs/01-domain-model.md` → Relationships (Modify)

> Append the project graph relationship block:
>
> ```
>   SubmitProjectRequest / Daily Watcher
>          │
>          ▼
>   DynamoDB ProjectRecord (PROJECT#<slug>) ◄── 1:1 unique ──► REPO#<canonical_repo_url>
>          │ 1                                        │ 1
>          │ tracks 0..* runs                         │ materializes 0..1 OKF v0.2 page
>          ▼ *                                        ▼ 1
>   AssessmentRunSummary               S3 Corpus Object (corpus/notes/projects/<slug>.md)
>                                                     │
>                                                     │ S3 EventBridge -> indexer-lambda
>                                                     ▼
>                                      okf-search DocumentRecord + Relations to corpus notes
> ```

### `.specs/portal/specs/01-domain-model.md` → Lifecycles and state machines (Add)

> ### Project submission, verification, assessment, and daily refresh lifecycle
>
> ```
>   [POST /api/v1/projects]
>          │ (valid forge URL + rate limit ok + unique repo lock)
>          ▼
>       [queued] ──────────────────────────► SQS: inkling-project-verify
>          │                                         ▲
>          │ (project-verifier-lambda, NO LLM)       │ (EventBridge daily cron:
>          ▼                                         │  project-watcher-lambda)
>     [verifying]                                    │
>          │                                         │
>          ├─ unreachable / private / empty / SSRF / oversized / spam
>          │  ──► [rejected] (status_reason recorded; LLM microVM NOT invoked)
>          │
>          ├─ daily_refresh AND remote_head_sha == last_assessed_commit
>          │  ──► [ready] (update last_checked_at only; LLM microVM NOT invoked)
>          │
>          └─ verified public repo & (first run OR remote_head_sha != last_assessed_commit)
>             ──► [assessing] ──► SQS: inkling-project-assess
>                                        │ (project-assessor-lambda: arm64 container microVM)
>                                        ▼
>                             [git shallow clone + nanus]
>                                        │
>                         ┌──────────────┴──────────────┐
>                  (valid OKF v0.2 +             (clone/agent/validation error)
>                   AssessmentOutput)                   │
>                         │                             ▼
>                         ▼                          [failed]
>             [PutObject corpus/notes/projects/<slug>.md
>              + Update DynamoDB ProjectRecord -> ready]
>                         │
>                         ▼
>             [S3 EventBridge -> SQS FIFO -> indexer-lambda
>              -> okf-search-wasm shards updated]
> ```

### `.specs/portal/specs/01-domain-model.md` → Required query patterns (Add)

> Append rows to the required query patterns table:
>
> | Query | Owner | Access pattern |
> |---|---|---|
> | List all projects (optional architecture/forge/status filter) | `api-lambda` | DynamoDB `Query` on `GSI1` (`gsi1_pk = "PROJECTS"`, descending `updated_at`), filtered and bounded in `portal-core` |
> | Build Home ecosystem comparison matrix | `api-lambda` | DynamoDB `Query` on `GSI2` (`gsi2_pk = "STATUS#ready"`), aggregated into `ProjectMatrixResponse` (cached `15 s` in Lambda RAM) |
> | Fetch single project detail and recent assessment runs | `api-lambda` | DynamoDB `GetItem` (`PROJECT#<slug>`) + `Query` (`ASSESSMENT#<slug>`, `ScanIndexForward: false`, `Limit: 10`) |
> | Register new project atomically with deduplication | `api-lambda` | DynamoDB `UpdateItem` (rate-limit bucket) + `TransactWriteItems` (`Put` `REPO#<url>` with `attribute_not_exists(pk)` + `Put` `PROJECT#<slug>`) + `SQS SendMessage` |
> | Select active projects for daily refresh sweep | `project-watcher-lambda` | DynamoDB `Query` on `GSI2` (`gsi2_pk = "STATUS#ready"`, ascending `last_checked_at`, bounded per sweep) |

---

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Responsibilities (Add)

> 5. Provision the DynamoDB single-table project index (`ProjectsTable`), two SQS standard queues with Dead-Letter Queues (`inkling-project-verify` and `inkling-project-assess`), the non-LLM `project-verifier-lambda`, the arm64 Docker container image `project-assessor-lambda` (running `git` and `nanus` in an isolated microVM), and the daily EventBridge schedule driving `project-watcher-lambda`.

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Single CloudFront distribution routing → Default-behavior SPA rewrite function (no global 404 masking) (Modify)

> Add `/projects/` alongside `/doc/`, `/graph/`, and `/relations/` in `spa-rewrite.js` so deep project routes always rewrite cleanly to `/index.html` even if a user navigates to a URL containing dots before client-side validation runs.

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Least-privilege IAM matrix (Modify)

> Update the existing `api-lambda` row to add DynamoDB and Stage-1 SQS permissions (narrowing its "Explicitly withheld" column from blanket SQS denial to withholding `inkling-corpus-changes.fifo` and `inkling-project-assess`), and append rows for the three project-pipeline Lambdas:
>
> | Principal | Allowed AWS actions & exact resources | Explicitly withheld |
> |---|---|---|
> | `api-lambda` role (updated) | Existing S3 + Secrets Manager grants plus `dynamodb:GetItem`, `dynamodb:Query`, `dynamodb:PutItem`, `dynamodb:UpdateItem`, `dynamodb:TransactWriteItems` on `ProjectsTable` and its `GSI1`/`GSI2` indexes; `sqs:SendMessage` on `inkling-project-verify` | Any `s3:PutObject`, `s3:DeleteObject`, `index-state/*`, `dynamodb:Scan`, `dynamodb:DeleteItem`, access to `inkling-corpus-changes.fifo` or `inkling-project-assess`, or `NANUS_LLM_SECRET_ARN` |
> | `project-verifier-lambda` role | `dynamodb:GetItem`, `dynamodb:UpdateItem`, `dynamodb:PutItem` on `ProjectsTable`; `sqs:ReceiveMessage`, `sqs:DeleteMessage`, `sqs:GetQueueAttributes` on `inkling-project-verify`; `sqs:SendMessage` on `inkling-project-assess` | Any S3 write, any Secrets Manager access (LLM keys strictly withheld from Stage 1) |
> | `project-assessor-lambda` role | `s3:GetObject` on `CorpusDataBucket/index/*` and `CorpusDataBucket/index-state/corpus-catalog.json`; `s3:PutObject` scoped strictly to `CorpusDataBucket/corpus/notes/projects/*`; `dynamodb:GetItem`, `dynamodb:UpdateItem`, `dynamodb:PutItem` on `ProjectsTable`; `sqs:ReceiveMessage`, `sqs:DeleteMessage`, `sqs:GetQueueAttributes` on `inkling-project-assess`; `secretsmanager:GetSecretValue` on `NANUS_LLM_SECRET_ARN` | Write/delete on any `corpus/` prefix outside `corpus/notes/projects/*`, write on `index/*` or `WebAssetsBucket/*`, access to CloudFront signing key or `X-Origin-Verify` secret |
> | `project-watcher-lambda` role | `dynamodb:Query` on `ProjectsTable` `GSI2`; `sqs:SendMessage` on `inkling-project-verify` | Direct invocation or enqueueing to `inkling-project-assess`, any S3 or Secrets Manager access |

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Implementation layout (Modify)

> Add `infra/lib/projects-construct.ts` to the `infra/lib/` tree:
>
> ```
> ├── lib/
> │   ├── ...
> │   ├── projects-construct.ts    ProjectsTable (DynamoDB + GSI1/GSI2), verify/assess SQS + DLQs,
> │   │                            project-verifier-lambda, project-assessor-lambda (DockerImageFunction),
> │   │                            project-watcher-lambda + EventBridge daily Rule
> ```

---

### `.specs/portal/specs/03-api-service.md` → Responsibilities (Add)

> 5. Serve the DynamoDB-backed project directory (`GET /api/v1/projects`), Home-page ecosystem comparison matrix (`GET /api/v1/projects/matrix`), and per-project detail (`GET /api/v1/projects/{slug}`), and accept rate-limited public repository submissions (`POST /api/v1/projects`) restricted to allowlisted GitHub, GitLab, Bitbucket, and Tangled HTTPS URLs.

### `.specs/portal/specs/03-api-service.md` → HTTP API contract → Routes (Add)

> Append rows to the routes table:
>
> | Method | Path | Request input | Success response | Purpose |
> |---|---|---|---|---|
> | `GET` | `/api/v1/projects` | Query: optional `arch` (comma-separated `ProjectArchitecture`), `forge` (`ProjectForge`), `status` (`ProjectStatus`), `q` (substring filter) | `200` `ProjectListResponse` | Lists tracked projects ordered by `updated_at` descending with per-architecture counts |
> | `GET` | `/api/v1/projects/matrix` | Query: optional `arch` (comma-separated `ProjectArchitecture`) | `200` `ProjectMatrixResponse` | Returns the aggregated techniques/features/methods/research × projects comparison matrix for `ready` projects |
> | `GET` | `/api/v1/projects/{slug}` | Path: `ProjectSlug` | `200` `ProjectDetailResponse` (or `404` `not_found`) | Returns full `ProjectRecord` metadata and up to 10 recent assessment runs |
> | `POST` | `/api/v1/projects` | JSON body: `SubmitProjectRequest` (`{ "repo_url": "https://..." }`, max `4 KiB`) | `202` `SubmitProjectResponse` (or `409` `conflict` with `details.slug`) | Validates allowlisted forge URL, checks rate limit, registers project atomically in DynamoDB, and enqueues Stage-1 verification |

### `.specs/portal/specs/03-api-service.md` → HTTP API contract → Error status mapping (Modify)

> Add `conflict` (`409`) to the error status mapping table:
>
> | `ErrorCode` | HTTP status | When returned |
> |---|---|---|
> | `conflict` | `409` | Submitted repository URL is already registered in `ProjectsTable` (`details.slug` returns the existing `ProjectSlug`) |

### `.specs/portal/specs/03-api-service.md` → Configuration (environment variables) (Add)

> | Variable | Required | Notes |
> |---|---|---|
> | `PROJECTS_TABLE_NAME` | Yes | DynamoDB `ProjectsTable` name |
> | `PROJECT_VERIFY_QUEUE_URL` | Yes | SQS queue URL for Stage-1 non-LLM verification (`inkling-project-verify`) |
> | `PROJECT_SUBMIT_GLOBAL_HOURLY_MAX` | No | Default `60`; hard ceiling `300` submissions/hour across all callers |
> | `PROJECT_SUBMIT_CLIENT_DAILY_MAX` | No | Default `10`; hard ceiling `50` submissions/day per hashed client IP |

### `.specs/portal/specs/03-api-service.md` → Implementation layout (Modify)

> Add project modules across the hexagonal workspace:
>
> - `crates/portal-types/src/project.rs` — `ProjectForge`, `ProjectSlug`, `ProjectStatus`, `ProjectArchitecture`, `ProjectRecord`, `ProjectSummary`, matrix DTOs, submission DTOs, and pipeline message types.
> - `crates/portal-core/src/repo_url.rs` — strict allowlisted forge URL parser, canonicalizer, clone-URL builder, and deterministic `ProjectSlug` generator.
> - `crates/portal-core/src/project_service.rs` — project listing, matrix aggregation, detail lookup, submission orchestration, and rate-limit policy.
> - `crates/portal-aws/src/dynamo_projects.rs` — `DynamoProjectStore` implementing `ProjectStore`.
> - `crates/portal-aws/src/sqs_projects.rs` — `SqsProjectQueue` implementing `ProjectQueue`.

---

### `.specs/portal/specs/04-index-rebuilder.md` → Responsibilities (Modify)

> Update responsibility #2 to include `notes/projects/` in the curated auto-admitted prefixes of `CorpusIndexScope` (`config/index-scope.json`):
>
> `include_prefixes`: `["notes/article/", "notes/github/", "notes/papers/", "notes/projects/", "notes/quantization/"]`.
>
> Every `corpus/notes/projects/<slug>.md` written by `project-assessor-lambda` emits an S3 `Object Created` EventBridge event, enters `inkling-corpus-changes.fifo`, and is incrementally merged into `okf-search` shards in sub-second time without manual intervention.

---

### `.specs/portal/specs/05-web-spa.md` → Routes and views (Modify)

> Update the `/` row and add `/projects`, `/projects/new`, and `/projects/[slug]` rows:
>
> | Route | View | Primary data sources | Purpose |
> |---|---|---|---|
> | `/` | Home, ecosystem dashboard & corpus entry | Worker `status()`, `GET /api/v1/projects/matrix` | L2a hero banner, primary search dock, **Inkling Ecosystem Matrix Dashboard** (techniques/features/methods/research × projects with architecture badges and `?arch=` filter), and curated corpus entry points |
> | `/projects` | Projects directory | `GET /api/v1/projects` | Top-level searchable/filterable listing of all Inkling 2 Mini projects with architecture labels, forge badges, assessment status, technique tags, and `+ Add project` CTA |
> | `/projects/new` | Add project submission | `POST /api/v1/projects` | Guided repository submission form for GitHub, GitLab, Bitbucket, and Tangled URLs with live client-side URL preview/validation, duplicate redirect handling (`409` → `/projects/[slug]`), and rate-limit feedback |
> | `/projects/[slug]` | Project description & OKF reader | `GET /api/v1/projects/{slug}` + Worker `lookup`/`relations` + `/api/v1/documents/presign` + signed `/corpus/notes/projects/<slug>.md` | Project metadata header (repo link, forge, architecture badges, commit SHA, status timeline, techniques/methods/research chips) paired with the BLAKE3-verified OKF v0.2 project page reader and clickable links into referenced corpus research notes |

### `.specs/portal/specs/05-web-spa.md` → Implementation layout (Modify)

> Add to `apps/web/src/`:
>
> - `routes/projects/+page.svelte` — Projects top-level explorer with architecture, forge, status, and text filters synced to URL params.
> - `routes/projects/new/+page.svelte` — Add Project submission page supporting GitHub, GitLab, Bitbucket, and Tangled URLs.
> - `routes/projects/[slug]/+page.svelte` — Per-project description page combining DynamoDB metadata, assessment status polling (while `queued`/`verifying`/`assessing`), rendered OKF v0.2 Markdown from S3, and corpus research references.
> - `lib/components/ProjectMatrixDashboard.svelte` — Home-page 2D matrix with architecture filter chips, category tabs (`All`, `Techniques`, `Features`, `Methods`, `Research`), sticky row/column headers, and keyboard-navigable scroll container.
> - `lib/components/ProjectCard.svelte` and `lib/components/ArchitectureBadge.svelte` — reusable Nordwand Mono project and platform/architecture label components.
> - `lib/projects/url.ts` — client-side forge URL validator/previewer mirroring `portal-core::repo_url`.

---

### `.specs/portal/specs/06-development.md` → Concrete limits and bounds (Add)

> ### Project index, submission, and assessment pipeline limits
>
> | Constant | Value | Units | Governs |
> |---|---|---|---|
> | `PROJECT_SLUG_BYTES_MAX` | `128` | bytes | Maximum ASCII byte length of a `ProjectSlug` |
> | `PROJECT_URL_BYTES_MAX` | `512` | bytes | Maximum UTF-8 byte length of a submitted repository URL |
> | `PROJECT_SUBMIT_BODY_BYTES_MAX` | `4_096` | bytes | Hard cap on `POST /api/v1/projects` JSON body size (4 KiB) |
> | `PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT` | `60` | submissions/hr | Default global submission rate bound |
> | `PROJECT_SUBMIT_GLOBAL_HOURLY_MAX` | `300` | submissions/hr | Hard ceiling on configurable global hourly submissions |
> | `PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT` | `10` | submissions/day | Default per-IP hashed daily submission bound |
> | `PROJECT_SUBMIT_CLIENT_DAILY_MAX` | `50` | submissions/day | Hard ceiling on configurable per-IP daily submissions |
> | `PROJECTS_LIST_MAX` | `500` | projects | Maximum projects returned in one `/api/v1/projects` or matrix response |
> | `PROJECTS_CACHE_TTL_SECONDS` | `15` | seconds | In-memory cache TTL in `api-lambda` for project list and matrix projections |
> | `PROJECT_RECENT_RUNS_MAX` | `10` | runs | Maximum assessment run summaries returned by `GET /api/v1/projects/{slug}` |
> | `PROJECT_DIMENSION_ITEMS_MAX` | `32` | items | Maximum techniques, features, or methods stored per `ProjectRecord` |
> | `PROJECT_RESEARCH_REFS_MAX` | `64` | refs | Maximum verified corpus `CorpusPath` references stored per `ProjectRecord` |
> | `PROJECT_REPO_BYTES_MAX` | `536_870_912` | bytes | Maximum repository size admitted by Stage-1 verifier (`512 MiB`) |
> | `PROJECT_VERIFY_TIMEOUT_SECONDS` | `30` | seconds | Lambda timeout for Stage-1 non-LLM `project-verifier-lambda` |
> | `PROJECT_VERIFY_MEMORY_MIB` | `512` | MiB | Provisioned arm64 RAM for `project-verifier-lambda` |
> | `PROJECT_ASSESS_TIMEOUT_SECONDS` | `900` | seconds | Lambda timeout for Stage-2 `project-assessor-lambda` container microVM (15 min) |
> | `PROJECT_ASSESS_MEMORY_MIB` | `3_072` | MiB | Provisioned arm64 RAM for `project-assessor-lambda` |
> | `PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB` | `4_096` | MiB | Ephemeral `/tmp` storage for shallow git clone and `nanus` workspace |
> | `PROJECT_ASSESS_MAX_CONCURRENCY` | `3` | executions | SQS ESM `maxConcurrency` cap bounding concurrent LLM microVMs |
> | `PROJECT_ASSESS_MAX_RECEIVE_COUNT` | `3` | attempts | SQS delivery attempts before redriving to `inkling-project-assess-dlq` |
> | `PROJECT_WATCHER_SWEEP_MAX` | `500` | projects | Maximum tracked projects enqueued per daily watcher run |
> | `PROJECT_POLL_INTERVAL_MS` | `5_000` | ms | Client-side polling interval on `/projects/[slug]` while status is `queued`/`verifying`/`assessing` |

### `.specs/portal/specs/06-development.md` → Security boundary test matrix (Add)

> Append rows to the security boundary test matrix:
>
> | Surface | Positive test | Mandatory negative-space tests |
> |---|---|---|
> | Forge URL parser (`portal-core::repo_url`, `apps/web`) | Canonical GitHub, GitLab (nested group), Bitbucket, and Tangled (`tangled.org`, `tangled.sh`, `@handle`) HTTPS URLs parse to deterministic `ProjectSlug` | `http://`, `ssh://`, `git@`, `file://`, userinfo `user:pass@`, non-allowlisted hosts, lookalike hostnames (`github.com.evil.tld`), query/fragment injection, path traversal `..`, >512 bytes |
> | Submission guard (`api-lambda`) | Valid new repo creates `PROJECT#<slug>` + `REPO#<url>` transactionally and returns `202` | Duplicate repo returns `409` with existing `slug` without enqueuing; exceeded client/global counter returns `429`; missing `X-Origin-Verify` returns `403` |
> | Stage-1 verifier (`project-verifier-lambda`) | Reachable public repo with new `HEAD` SHA transitions `verifying -> assessing` and enqueues `ProjectAssessMessage`; unchanged `daily_refresh` short-circuits to `ready` | Private/404 repo, empty repo, redirect to non-allowlisted host, private/loopback/metadata IP (`169.254.169.254`, `127.0.0.1`, RFC1918), oversized repo (>512 MiB) -> `rejected` without touching `inkling-project-assess` |
> | Stage-2 assessor (`services/project-assessor`) | Clones exact verified SHA with hooks disabled, generates valid OKF v0.2 Markdown + schema-valid `AssessmentOutput`, writes only `corpus/notes/projects/<slug>.md` | Malicious `.git` hooks never execute; hallucinated corpus paths stripped/flagged before write; invalid OKF Markdown fails closed to `status = "failed"` without writing S3; IAM policy denies S3 writes outside `corpus/notes/projects/*` |

### `.specs/portal/specs/06-development.md` → Verification gates (Add)

> Append row to verification gates:
>
> | Scope | Command | Purpose |
> |---|---|---|
> | Assessor container build & contract tests | `docker build --platform linux/arm64 services/project-assessor` + assessor schema/OKF validation unit tests | Verifies arm64 Lambda container image builds cleanly and validates OKF v0.2 + `AssessmentOutput` contracts offline |

---

### `.specs/portal/specs/07-design-guide.md` → Route-level surface and component guidance (Modify)

> 1. **Persistent shell (`Header.svelte`):** Add `Projects` as the first primary navigation link (`/projects`) alongside `Search`, `Graph`, `Relations`, and `Status`, keeping the sticky `56px` bar single-line on desktop.
> 2. **Home (`/`) — Ecosystem Matrix Dashboard:** Place the **Inkling Ecosystem Matrix** section directly below the search dock and above the curated corpus entry points:
>    - Top bar (`--surface-banner`, `1px solid --border-subtle`): summary metrics (`projects tracked`, `architectures`, `corpus citations`), interactive architecture filter chips (`All`, `CUDA`, `Metal`, `CPU`, `Vulkan`, `WebGPU`, `ROCm`, `TPU`, `MLX`, `Other` using `--border-strong` boundaries and `--accent-primary` active fill), category filter tabs (`All`, `Techniques`, `Features`, `Methods`, `Research`), and a high-contrast `+ Add project` link (`/projects/new`).
>    - Matrix table inside `<div class="table-wrap" tabindex="0">` (`overflow-x: auto`): sticky left column listing techniques/features/methods/research (with category eyebrow tag and clickable `/doc/...` link for `research` rows), project column headers displaying project name (link to `/projects/[slug]`) + architecture badge(s), and high-contrast presence markers (`●` in `--status-verified` with explicit `aria-label="<project> uses <dimension>"`). Zero horizontal page overflow down to `320px`.
> 3. **Projects (`/projects`):** Filter rail / toolbar (`architecture`, `forge`, `status`, text filter) + responsive card grid (`--surface-panel`, `2px solid --accent-primary` top accent rule for `ready` projects, `--status-warning` for in-progress `queued`/`verifying`/`assessing`, `--status-danger` for `rejected`/`failed`), each card showing `ArchitectureBadge` pills, forge label, summary, technique chips, and `View project →` link.
> 4. **Add Project (`/projects/new`):** Centered single-column form (`max-width: 680px`) on `--surface-panel` with supported forge badges (`GitHub`, `GitLab`, `Bitbucket`, `Tangled`), `--border-strong` URL input (`44px` minimum height), live parsed-repo preview (`forge`, `owner/repo`, `slug`), clear explanation of the two-stage verification + `nanus` assessment pipeline, and accessible error/duplicate callouts (`role="alert"`).
> 5. **Project Description (`/projects/[slug]`):** Same `2-column` reading layout (`>= 1080px`: `70ch` primary column + `300px` sticky right rail) as `/doc/[...path]`. Top project metadata header card displays architecture badges, external repo link (`rel="noopener noreferrer"`), assessed commit SHA, techniques/features/methods chips, and clickable corpus research reference links; below it renders the BLAKE3-verified OKF v0.2 project page prose (or an honest live-polling progress card while `queued`/`verifying`/`assessing`).

---

### Adds `.specs/portal/specs/08-project-assessment-pipeline.md` (New canonical page)

> On merge, create `.specs/portal/specs/08-project-assessment-pipeline.md` containing:
>
> 1. **Responsibilities:** Own the DynamoDB `ProjectsTable` index, Stage-1 no-LLM URL/hygiene verifier (`project-verifier-lambda`), Stage-2 isolated arm64 AWS Lambda container microVM (`project-assessor-lambda` running `git` + `nanus`), OKF v0.2 project page generation contract, and Stage-3 daily upstream change watcher (`project-watcher-lambda`).
> 2. **DynamoDB single-table index (`ProjectsTable`):**
>    - Table name `inkling-projects-<env>`, billing `PAY_PER_REQUEST`, encryption AWS-managed, `TTL` attribute `ttl_epoch`, PITR enabled in `prod`.
>    - Key schema: `pk` (S), `sk` (S); `GSI1` (`gsi1_pk` S, `gsi1_sk` S, projection `ALL`); `GSI2` (`gsi2_pk` S, `gsi2_sk` S, projection `ALL`).
>    - Item families: `PROJECT#<slug>` / `METADATA`, `REPO#<canonical_repo_url>` / `UNIQUE`, `ASSESSMENT#<slug>` / `RUN#<started_at>#<run_id>`, and `RATELIMIT#<scope>#<window>` / `SUBMISSIONS` (auto-expired via `ttl_epoch`).
> 3. **Stage-1 Preflight Verifier (`project-verifier-lambda`, Rust, NO LLM):**
>    - Consumes `inkling-project-verify` SQS queue (`batchSize: 5`, `timeout: 30s`, `memory: 512 MiB`, DLQ after 3 attempts).
>    - Validates canonical URL against forge allowlist and performs DNS/IP SSRF guard rejecting loopback, link-local, RFC1918, ULA, and metadata addresses before outbound HTTPS requests.
>    - Probes remote git refs via Git Smart HTTP (`GET <clone_url>/info/refs?service=git-upload-pack`, redirect allowlist restricted to same forge) and optional public forge metadata API (for size, default branch, visibility, archive/empty status).
>    - Enforces hygiene checks: public readability, non-empty commit history, valid `HEAD` commit SHA, repo size `<= 512 MiB`, and basic repository hygiene (rejecting empty/unreachable/redirect-escape repos with `status = "rejected"` and structured `status_reason`).
>    - For `daily_refresh` triggers, compares `remote_head_sha` against `ProjectRecord.last_assessed_commit`; if unchanged, updates `last_checked_at` and exits with zero LLM microVM invocation.
>    - Enforces **in-flight deduplication** via an atomic DynamoDB conditional lease on `PROJECT#<slug>` (`assessment_lease_run_id`, `assessment_lease_expires_at = now + PROJECT_ASSESS_LEASE_SECONDS`): if another active run already holds an unexpired lease for the same project (or `last_assessed_commit == remote_head_sha`), Stage 1 logs `skipped_duplicate_inflight` / `unchanged` and exits cleanly without enqueueing Stage 2.
>    - When verified, leased, and new/changed, transitions DynamoDB `status = "assessing"`, records the run start, and enqueues `ProjectAssessMessage` onto the FIFO queue `inkling-project-assess.fifo` (`MessageGroupId = slug`, `MessageDeduplicationId = "<slug>-<commit_sha>"`) for paired per-project deduplication.
> 4. **Stage-2 Assessment MicroVM (`project-assessor-lambda`, arm64 Lambda Container Image):**
>    - Consumes `inkling-project-assess.fifo` SQS FIFO queue (`batchSize: 1`, `maxConcurrency: 3`, `visibilityTimeout: 1080s`, `timeout: 900s`, `memory: 3008 MiB`, `ephemeralStorage: 4096 MiB`, DLQ after 3 attempts).
>    - Verifies on entry that `ProjectRecord.assessment_lease_run_id == msg.run_id` (paired assertion preventing stale duplicate executions); clears the lease upon writing `ready` or `failed`.
>    - Each invocation runs in an isolated AWS Lambda Firecracker microVM and prepares an ephemeral `/tmp/work/<run_id>` directory cleaned in a `finally` hook.
>    - Shallow-clones the exact verified commit (`git clone --depth 1 --single-branch --no-tags --filter=blob:limit=1m -c core.hooksPath=/dev/null -c protocol.file.allow=never`) and verifies the checked-out `HEAD` matches `ProjectAssessMessage.commit_sha`.
>    - Loads the live Inkling corpus catalog (compact list of indexed `CorpusPath`, title, concept type, and tags sourced from S3 `index/manifest.osnm` + `meta-*.osns` via bundled `okf-search` helper) and `config/project-taxonomy.json` (`index-state/taxonomy.json`) so `nanus` normalizes technique/feature/method names into the curated vocabulary and links back to real corpus notes.
>    - Executes **`nanus`** (`https://github.com/antstanley/nanus`) with a **configurable LLM backend** (`NANUS_PROVIDER`, `NANUS_MODEL`, optional `NANUS_BASE_URL`, and credentials from `NANUS_LLM_SECRET_ARN` in Secrets Manager — starting with Claude/`anthropic` and switchable via environment config to `inkling-2-mini` once `nanus` supports it).
>    - `nanus` emits:
>      1. An **OKF v0.2 Markdown project page** with required YAML frontmatter (`type: project`, `title`, `description`, `resource: <canonical_repo_url>`, `tags`, `trust`, `lifecycle`, `sources`), structured architecture/methods/implementation sections, and relative Markdown links (`../papers/...`, `../quantization/...`, `../article/...`, `../github/...`) plus `[^label]` footnote citations to referenced corpus research notes.
>      2. A JSON **`AssessmentOutput`** payload containing canonical `architectures[]`, `techniques[]`, `features[]`, `methods[]`, `research_refs[]`, `primary_language`, `license`, and `inkling_relevance`.
>    - Post-agent deterministic validation gate (before writing S3 or DynamoDB):
>      - Validates `AssessmentOutput` against `canonical-types.schema.json`.
>      - Verifies every path in `research_refs` exists in the live corpus catalog (dropping or rejecting hallucinated paths).
>      - Parses the generated Markdown through `okf-search` to confirm valid OKF v0.2 structure, zero fatal errors, and byte length `<= CORPUS_DOCUMENT_BYTES_MAX`.
>      - Computes BLAKE3 `source_hash` (`blake3:<64-hex>`).
>    - Writes `s3://<CorpusDataBucket>/corpus/notes/projects/<slug>.md` (`Content-Type: text/markdown; charset=utf-8`), which automatically triggers EventBridge → SQS FIFO → `indexer-lambda` to update the browser `okf-search-wasm` index.
>    - Commits updated `ProjectRecord` (`status = "ready"`, `corpus_path = "notes/projects/<slug>.md"`, `last_assessed_commit`, `architectures`, `techniques`, `features`, `methods`, `research_refs`, `source_hash`, `assessment_count + 1`) and closes the `ASSESSMENT#<slug>` run record in DynamoDB.
> 5. **Stage-3 Daily Change Watcher (`project-watcher-lambda`, Rust, EventBridge Schedule):**
>    - Triggered once daily (`cron(0 3 * * ? *)` UTC) by an EventBridge Rule.
>    - Queries `ProjectsTable` `GSI2` (`gsi2_pk = "STATUS#ready"`, ordered by `last_checked_at` ascending, bounded by `PROJECT_WATCHER_SWEEP_MAX`).
>    - Enqueues one `ProjectVerifyMessage { trigger: "daily_refresh", ... }` per project onto `inkling-project-verify` with staggered SQS `DelaySeconds` (`0..=900`) to smooth outbound forge traffic.
>    - Never invokes `project-assessor-lambda` directly; Stage-1 verifier decides whether `HEAD` changed before engaging the LLM microVM.

---

## Type changes

```json
{
  "$comment": "Fragment for 2026-12-10-projects_explorer_and_assessment_pipeline. Folds into .specs/portal/specs/canonical-types.schema.json on merge.",
  "$defs": {
    "ProjectForge": {
      "description": "Allowlisted Git hosting forge supported for project submission and assessment.",
      "type": "string",
      "enum": ["github", "gitlab", "bitbucket", "tangled"]
    },
    "ProjectSlug": {
      "description": "Deterministic URL-safe project identifier derived from forge, owner namespace, and repository name.",
      "type": "string",
      "minLength": 3,
      "maxLength": 128,
      "pattern": "^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$"
    },
    "ProjectStatus": {
      "description": "Lifecycle state of a tracked project across submission, Stage-1 verification, and Stage-2 nanus assessment.",
      "type": "string",
      "enum": ["queued", "verifying", "assessing", "ready", "rejected", "failed"]
    },
    "ProjectArchitecture": {
      "description": "Canonical compute platform or hardware architecture label for a project.",
      "type": "string",
      "enum": ["cuda", "metal", "cpu", "vulkan", "webgpu", "rocm", "tpu", "mlx", "other"]
    },
    "MatrixDimensionKind": {
      "description": "Axis category for rows in the Home-page Inkling Ecosystem Matrix.",
      "type": "string",
      "enum": ["technique", "feature", "method", "research"]
    },
    "AssessmentTrigger": {
      "description": "Event source that initiated a project verification or assessment run.",
      "type": "string",
      "enum": ["submission", "daily_refresh", "manual"]
    },
    "ProjectRecord": {
      "description": "Canonical DynamoDB index entry representing one Inkling 2 Mini related project.",
      "type": "object",
      "required": [
        "slug",
        "display_name",
        "forge",
        "canonical_repo_url",
        "clone_url",
        "status",
        "architectures",
        "techniques",
        "features",
        "methods",
        "research_refs",
        "submitted_at",
        "updated_at",
        "assessment_count"
      ],
      "additionalProperties": false,
      "properties": {
        "slug": { "$ref": "#/$defs/ProjectSlug" },
        "display_name": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "summary": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "forge": { "$ref": "#/$defs/ProjectForge" },
        "canonical_repo_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "clone_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "default_branch": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "last_assessed_commit": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
        "latest_seen_commit": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
        "corpus_path": { "$ref": "#/$defs/CorpusPath" },
        "source_hash": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/ContentHash" },
        "status": { "$ref": "#/$defs/ProjectStatus" },
        "status_reason": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "assessment_lease_run_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "assessment_lease_expires_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "architectures": {
          "type": "array",
          "maxItems": 9,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/ProjectArchitecture" }
        },
        "techniques": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "features": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "methods": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "research_refs": {
          "type": "array",
          "maxItems": 64,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/CorpusPath" }
        },
        "primary_language": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "license": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "submitted_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "last_checked_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "last_assessed_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "updated_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "assessment_count": { "type": "integer", "minimum": 0 }
      }
    },
    "ProjectSummary": {
      "description": "Compact project projection returned in directory listings and dashboard matrix payloads.",
      "type": "object",
      "required": [
        "slug",
        "display_name",
        "forge",
        "canonical_repo_url",
        "status",
        "architectures",
        "techniques",
        "features",
        "methods",
        "research_refs",
        "updated_at"
      ],
      "additionalProperties": false,
      "properties": {
        "slug": { "$ref": "#/$defs/ProjectSlug" },
        "display_name": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "summary": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "forge": { "$ref": "#/$defs/ProjectForge" },
        "canonical_repo_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "corpus_path": { "$ref": "#/$defs/CorpusPath" },
        "status": { "$ref": "#/$defs/ProjectStatus" },
        "architectures": {
          "type": "array",
          "maxItems": 9,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/ProjectArchitecture" }
        },
        "techniques": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "features": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "methods": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "research_refs": {
          "type": "array",
          "maxItems": 64,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/CorpusPath" }
        },
        "primary_language": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "last_assessed_commit": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
        "last_assessed_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "updated_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "AssessmentRunSummary": {
      "description": "Audit summary of one verification or nanus assessment execution for a project.",
      "type": "object",
      "required": ["run_id", "slug", "trigger", "status", "started_at"],
      "additionalProperties": false,
      "properties": {
        "run_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "slug": { "$ref": "#/$defs/ProjectSlug" },
        "trigger": { "$ref": "#/$defs/AssessmentTrigger" },
        "status": { "$ref": "#/$defs/ProjectStatus" },
        "commit_sha": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
        "duration_ms": { "type": "integer", "minimum": 0 },
        "error_code": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/ErrorCode" },
        "message": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "started_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "completed_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "SubmitProjectRequest": {
      "description": "Public request payload for POST /api/v1/projects.",
      "type": "object",
      "required": ["repo_url"],
      "additionalProperties": false,
      "properties": {
        "repo_url": {
          "allOf": [
            { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
            { "maxLength": 512 }
          ]
        }
      }
    },
    "SubmitProjectResponse": {
      "description": "Accepted response payload for POST /api/v1/projects.",
      "type": "object",
      "required": ["project", "already_existed"],
      "additionalProperties": false,
      "properties": {
        "project": { "$ref": "#/$defs/ProjectRecord" },
        "already_existed": { "type": "boolean" }
      }
    },
    "ArchitectureCount": {
      "description": "Count of projects tagged with one compute platform or hardware architecture.",
      "type": "object",
      "required": ["architecture", "count"],
      "additionalProperties": false,
      "properties": {
        "architecture": { "$ref": "#/$defs/ProjectArchitecture" },
        "count": { "type": "integer", "minimum": 0 }
      }
    },
    "ProjectListResponse": {
      "description": "Response payload for GET /api/v1/projects.",
      "type": "object",
      "required": ["projects", "total_count", "architectures", "generated_at"],
      "additionalProperties": false,
      "properties": {
        "projects": {
          "type": "array",
          "maxItems": 500,
          "items": { "$ref": "#/$defs/ProjectSummary" }
        },
        "total_count": { "type": "integer", "minimum": 0 },
        "architectures": {
          "type": "array",
          "maxItems": 9,
          "items": { "$ref": "#/$defs/ArchitectureCount" }
        },
        "generated_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "ProjectDetailResponse": {
      "description": "Response payload for GET /api/v1/projects/{slug}.",
      "type": "object",
      "required": ["project", "recent_runs"],
      "additionalProperties": false,
      "properties": {
        "project": { "$ref": "#/$defs/ProjectRecord" },
        "recent_runs": {
          "type": "array",
          "maxItems": 10,
          "items": { "$ref": "#/$defs/AssessmentRunSummary" }
        }
      }
    },
    "MatrixDimension": {
      "description": "One technique, feature, method, or corpus research axis entry in the ecosystem matrix.",
      "type": "object",
      "required": ["id", "kind", "label", "project_count"],
      "additionalProperties": false,
      "properties": {
        "id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "kind": { "$ref": "#/$defs/MatrixDimensionKind" },
        "label": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "corpus_path": { "$ref": "#/$defs/CorpusPath" },
        "project_count": { "type": "integer", "minimum": 1 }
      }
    },
    "MatrixCell": {
      "description": "Sparse matrix coordinate recording that a project uses or cites a given dimension.",
      "type": "object",
      "required": ["project_slug", "dimension_id"],
      "additionalProperties": false,
      "properties": {
        "project_slug": { "$ref": "#/$defs/ProjectSlug" },
        "dimension_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
      }
    },
    "ProjectMatrixResponse": {
      "description": "Response payload for GET /api/v1/projects/matrix powering the Home-page dashboard.",
      "type": "object",
      "required": [
        "projects",
        "architectures",
        "dimensions",
        "cells",
        "selected_architectures",
        "generated_at"
      ],
      "additionalProperties": false,
      "properties": {
        "projects": {
          "type": "array",
          "maxItems": 500,
          "items": { "$ref": "#/$defs/ProjectSummary" }
        },
        "architectures": {
          "type": "array",
          "maxItems": 9,
          "items": { "$ref": "#/$defs/ArchitectureCount" }
        },
        "dimensions": {
          "type": "array",
          "items": { "$ref": "#/$defs/MatrixDimension" }
        },
        "cells": {
          "type": "array",
          "items": { "$ref": "#/$defs/MatrixCell" }
        },
        "selected_architectures": {
          "type": "array",
          "maxItems": 9,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/ProjectArchitecture" }
        },
        "generated_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "ProjectVerifyMessage": {
      "description": "SQS message consumed by Stage-1 non-LLM project-verifier-lambda.",
      "type": "object",
      "required": [
        "run_id",
        "slug",
        "canonical_repo_url",
        "clone_url",
        "forge",
        "trigger",
        "enqueued_at"
      ],
      "additionalProperties": false,
      "properties": {
        "run_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "slug": { "$ref": "#/$defs/ProjectSlug" },
        "canonical_repo_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "clone_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "forge": { "$ref": "#/$defs/ProjectForge" },
        "trigger": { "$ref": "#/$defs/AssessmentTrigger" },
        "enqueued_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "ProjectAssessMessage": {
      "description": "SQS message emitted by Stage-1 verifier and consumed by Stage-2 nanus Lambda microVM.",
      "type": "object",
      "required": [
        "run_id",
        "slug",
        "canonical_repo_url",
        "clone_url",
        "forge",
        "default_branch",
        "commit_sha",
        "trigger",
        "enqueued_at"
      ],
      "additionalProperties": false,
      "properties": {
        "run_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "slug": { "$ref": "#/$defs/ProjectSlug" },
        "canonical_repo_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "clone_url": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Url" },
        "forge": { "$ref": "#/$defs/ProjectForge" },
        "default_branch": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "commit_sha": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
        "trigger": { "$ref": "#/$defs/AssessmentTrigger" },
        "enqueued_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "TaxonomyTerm": {
      "description": "One curated vocabulary entry normalizing a technique, feature, or method and optionally linking back to its canonical OKF corpus note.",
      "type": "object",
      "required": ["id", "kind", "label", "aliases"],
      "additionalProperties": false,
      "properties": {
        "id": {
          "type": "string",
          "minLength": 2,
          "maxLength": 64,
          "pattern": "^[a-z0-9][a-z0-9-]{0,62}[a-z0-9]$"
        },
        "kind": {
          "type": "string",
          "enum": ["technique", "feature", "method"]
        },
        "label": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "aliases": {
          "type": "array",
          "maxItems": 32,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "corpus_path": { "$ref": "#/$defs/CorpusPath" },
        "description": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
      }
    },
    "ProjectTaxonomy": {
      "description": "Versioned curated taxonomy manifest (config/project-taxonomy.json) normalizing project matrix dimensions and corpus links.",
      "type": "object",
      "required": ["schema_version", "terms", "updated_at"],
      "additionalProperties": false,
      "properties": {
        "schema_version": { "type": "integer", "const": 1 },
        "terms": {
          "type": "array",
          "maxItems": 256,
          "items": { "$ref": "#/$defs/TaxonomyTerm" }
        },
        "updated_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" }
      }
    },
    "AssessmentOutput": {
      "description": "Structured metadata sidecar emitted by nanus alongside the OKF v0.2 project Markdown page.",
      "type": "object",
      "required": [
        "display_name",
        "summary",
        "architectures",
        "techniques",
        "features",
        "methods",
        "research_refs",
        "inkling_relevance"
      ],
      "additionalProperties": false,
      "properties": {
        "display_name": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "summary": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "architectures": {
          "type": "array",
          "minItems": 1,
          "maxItems": 9,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/ProjectArchitecture" }
        },
        "techniques": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "features": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "methods": {
          "type": "array",
          "maxItems": 32,
          "uniqueItems": true,
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" }
        },
        "research_refs": {
          "type": "array",
          "maxItems": 64,
          "uniqueItems": true,
          "items": { "$ref": "#/$defs/CorpusPath" }
        },
        "primary_language": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "license": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "inkling_relevance": {
          "type": "string",
          "enum": ["high", "medium", "low"]
        }
      }
    }
  }
}
```

---

## Implementation notes

Ordered build sequence and exact codebase entry points:

1. **Scope manifest:** Add `"notes/projects/"` to `include_prefixes` in `config/index-scope.json:4-9`.
2. **Leaf types & limits (`crates/portal-types`):**
   - Add `crates/portal-types/src/project.rs` and re-export from `crates/portal-types/src/lib.rs:7-28`.
   - Add project/pipeline limit constants and compile-time assertions in `crates/portal-types/src/limits.rs:134-153`.
   - Extend `crates/portal-types/tests/schema_compliance.rs` to validate all new DTOs against the updated schema.
3. **Pure domain logic & ports (`crates/portal-core`):**
   - Add `ProjectStore`, `ProjectQueue`, and `RepoInspector` traits in `crates/portal-core/src/ports.rs:10-117` (plus in-memory test fakes in `crates/portal-core/src/fakes.rs`).
   - Add `crates/portal-core/src/repo_url.rs` (GitHub/GitLab/Bitbucket/Tangled canonicalization + `ProjectSlug` derivation + property tests).
   - Add `crates/portal-core/src/project_service.rs` (submission, rate-limit check, directory filtering, and `ProjectMatrixResponse` aggregation) and `crates/portal-core/src/project_verifier.rs` (Stage-1 non-LLM decision state machine).
4. **AWS adapters (`crates/portal-aws`):**
   - Add `aws-sdk-dynamodb` and `aws-sdk-sqs` to workspace `Cargo.toml:45-76`.
   - Implement `crates/portal-aws/src/dynamo_projects.rs` (`DynamoProjectStore` with `TransactWriteItems` deduplication and TTL rate-limit counters) and `crates/portal-aws/src/sqs_projects.rs` (`SqsProjectQueue`).
5. **API Lambda (`crates/api-lambda`):**
   - Extend `ApiConfig` (`crates/api-lambda/src/config.rs`) and composition root (`crates/api-lambda/src/main.rs:15-60`) with DynamoDB + SQS adapters (plus local-dev in-memory/file store support in `crates/api-lambda/src/local_fs.rs`).
   - Wire `/api/v1/projects`, `/api/v1/projects/matrix`, and `/api/v1/projects/{slug}` routes in `crates/api-lambda/src/router.rs:87-95` and add integration tests in `crates/api-lambda/tests/api_router.rs`.
6. **Stage-1 Verifier & Stage-3 Daily Watcher Lambdas:**
   - Add workspace crates `crates/project-verifier-lambda` (non-LLM HTTPS git `info/refs` + forge metadata probe with SSRF IP filter) and `crates/project-watcher-lambda` (daily `GSI2` sweep enqueueing staggered `daily_refresh` messages).
7. **Stage-2 Assessor Container MicroVM (`services/project-assessor`):**
   - Build arm64 `Dockerfile` bundling `git`, `okf-search` corpus-catalog/validator binary, `nanus`, and the Lambda Runtime Interface entrypoint.
   - Implement shallow clone, corpus catalog lookup, `nanus` invocation, deterministic OKF v0.2 + `AssessmentOutput` validation gate, S3 `PutObject` (`corpus/notes/projects/<slug>.md`), and DynamoDB update.
8. **Infrastructure (`infra/`):**
   - Extend `infra/lib/config.ts:29-83` with `nanusLlmSecretArn`, `projectVerifierLambdaCodeDir`, `projectWatcherLambdaCodeDir`, and `projectAssessorImageDir`.
   - Add `infra/lib/projects-construct.ts` and compose it in `infra/lib/portal-stack.ts:24-86`.
   - Update `infra/lib/compute-construct.ts:123-160` IAM grants for `api-lambda` and add `/projects/` rewrite guard to `infra/lib/spa-rewrite.js:38-42`.
   - Add CDK template security assertions in `infra/tests/portal-stack.test.ts` and update `.github/workflows/_deploy.yml:50-115` to build the two new Rust Lambdas and container image.
9. **SvelteKit 3 SPA (`apps/web`):**
   - Mirror new limits in `apps/web/src/lib/limits.ts:1-69`, add valibot schemas in `apps/web/src/lib/schemas.ts`, and add `listProjects`, `getProjectMatrix`, `getProject`, and `submitProject` in `apps/web/src/lib/api/client.ts:34-97`.
   - Add `Projects` nav link in `apps/web/src/lib/components/Header.svelte:88-117`.
   - Build `ProjectMatrixDashboard.svelte`, `ProjectCard.svelte`, and `ArchitectureBadge.svelte`, and mount `ProjectMatrixDashboard` on `apps/web/src/routes/+page.svelte:25-90`.
   - Create `apps/web/src/routes/projects/+page.svelte`, `apps/web/src/routes/projects/new/+page.svelte`, and `apps/web/src/routes/projects/[slug]/+page.svelte` (reusing `#lib/markdown/loader.ts` and `#lib/components/ProvenanceCard.svelte`).

---

## Merge plan

1. Verify implementation completeness via `spec-reviewer` R3 (change spec vs code) and confirm every verification gate in `06-development.md` passes.
2. Apply each `Proposed changes` block to its target canonical page and bump each touched page's `**Date:**` to the merge date.
3. Create `.specs/portal/specs/08-project-assessment-pipeline.md` from the proposed structure and add it to `.specs/portal/README.md`.
4. Fold all 20 `$defs` from `Type changes` into `.specs/portal/specs/canonical-types.schema.json`.
5. Flip this file's `**Status:**` to `Merged`, add `**Merged:** YYYY-MM-DD`, and move it to `.specs/changes/merged/`.
6. Update `.specs/README.md` to remove this file from the pending change specs list while keeping the pointer to `.specs/changes/merged/`.

---

## Assumptions and open questions

**Assumptions**

- Every AWS Lambda execution environment runs inside an isolated Firecracker microVM with configurable `/tmp` ephemeral storage up to `10 GiB` and `15 min` maximum execution time, sufficient for shallow-cloning and assessing Inkling 2 Mini repositories.
- GitHub, GitLab, Bitbucket, and Tangled (`tangled.org` / `tangled.sh`) expose public repositories over Git Smart HTTP (`GET <clone_url>/info/refs?service=git-upload-pack`) without authentication so Stage-1 verification can inspect `HEAD` commit SHAs without cloning full histories.
- S3 `Object Created` EventBridge rules (`corpus/*.md`) already match nested keys such as `corpus/notes/projects/<slug>.md`, so adding `"notes/projects/"` to `config/index-scope.json` wires newly assessed project pages into `okf-search-wasm` automatically.

**Decisions**

- *Two-stage event pipeline (no-LLM verifier before LLM microVM).* **Gate the container microVM behind a lightweight Rust `project-verifier-lambda` that checks URL validity, SSRF safety, public git reachability, `HEAD` commit diffing, and repo hygiene bounds without LLM access.** Prevents spam, dead URLs, private repos, and unchanged daily checks from incurring container cold starts or LLM token costs, and isolates LLM API credentials strictly to Stage 2.
- *Single-table DynamoDB index (`ProjectsTable`) with transactional deduplication.* **Store `PROJECT#<slug>`, `REPO#<url>` uniqueness locks, `ASSESSMENT#<slug>` run history, and TTL-expired rate-limit counters in one on-demand DynamoDB table with `GSI1` and `GSI2`.** Eliminates table scans, prevents race-condition duplicate submissions, and avoids introducing an auxiliary cache or relational database.
- *Dedicated arm64 AWS Lambda container image for Stage 2.* **Package `git`, `okf-search` validation tooling, and `nanus` in a container image Lambda (`3008 MiB` RAM, `4096 MiB` `/tmp`, `maxConcurrency: 3`) invoked asynchronously via SQS.** Gives `nanus` a clean POSIX git workspace inside an isolated Firecracker microVM while strictly bounding concurrent LLM spend.
- *Project pages stored under `corpus/notes/projects/<slug>.md`.* **Write assessed OKF v0.2 project pages into S3 `corpus/notes/projects/` and add `"notes/projects/"` to `config/index-scope.json` while keeping existing `notes/github/` untouched.** Makes every assessed project a first-class searchable and linkable node in `okf-search-wasm`, `/relations`, and `/graph` without clobbering manually authored notes.
- *Daily watcher delegates diff checks to Stage-1 verifier.* **Have `project-watcher-lambda` enqueue staggered `daily_refresh` messages to `inkling-project-verify` rather than duplicating git/forge HTTP checks.** Keeps all outbound forge reachability, SSRF protection, and `HEAD` SHA comparison logic in a single audited Rust Lambda.
- *Stage-1 in-flight deduplication via DynamoDB lease + SQS FIFO.* **Acquire an atomic conditional lease (`assessment_lease_run_id`, `assessment_lease_expires_at`) in DynamoDB during Stage-1 verification and dispatch to `inkling-project-assess.fifo` keyed by `MessageGroupId = slug` and `MessageDeduplicationId = "<slug>-<commit_sha>"`.** Guarantees duplicate submissions or overlapping daily watcher runs never spin up concurrent Stage-2 LLM microVMs for the same project.
- *Configurable `nanus` LLM backend (pinned to `nanus` `v0.1.0` / `81f2788105f51dd0d0231e567a2f23ae67e955ba`).* **Parameterize `services/project-assessor` with `NANUS_PROVIDER`, `NANUS_MODEL`, optional `NANUS_BASE_URL`, `NANUS_CONTEXT_MODE`, `NANUS_STREAM_USAGE`, and `NANUS_LLM_SECRET_ARN`, rendering a per-job `config_version = 1` TOML config.** Built-in providers (`anthropic`, `openai`, `deepseek`, `zai`, `inception`) configure top-level keys, while any custom provider name (e.g. `inkling-2-mini`) emits a `[providers.<name>]` `type = "openai-chat-completions"` table (introduced in `nanus` `v0.1.0` PR #26) with optional `<NAME>_API_KEY` credentials.
- *Curated vocabulary with corpus links (`config/project-taxonomy.json`).* **Normalize techniques, features, and methods against a versioned curated taxonomy mapping aliases to canonical slugs and optional `corpus_path` targets.** Keeps the Home ecosystem matrix clean, prevents synonym fragmentation, and links techniques directly back into the Inkling research corpus.
- *Git Smart HTTP only for forge verification.* **Use Git Smart HTTP (`/info/refs?service=git-upload-pack`) across GitHub, GitLab, Bitbucket, and Tangled (`tangled.org` / `tangled.sh`).** Eliminates per-forge API auth and ATProto knot-resolution complexity while working uniformly across all four forges.
- *Day-one project seeding (`scripts/seed-projects.sh`).* **Include a deterministic seed manifest (`config/seed-projects.json`) and idempotent seeding script covering existing `notes/github/` repos plus initial Inkling 2 Mini ecosystem projects (`inkling-2-mini-metal-kernel-tuning`, `inkling-llama-hive`, `inky-lambda`, `inky`).** Ensures the Home matrix dashboard and `/projects` directory are populated immediately after stack deployment.

**Open questions**

- None remaining (`nanus` `v0.1.0` / `81f2788105f51dd0d0231e567a2f23ae67e955ba` ships generic `[providers.<name>]` `openai-chat-completions` instances and `--config <PATH> run --context-mode <managed|legacy>`, now wired directly in `services/project-assessor`).
