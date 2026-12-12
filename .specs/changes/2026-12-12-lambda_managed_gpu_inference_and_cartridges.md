# Change: AWS Lambda Managed GPU Inference with Inkling 2 Mini and Research Corpus Cartridges

**Status:** Proposed · **Date:** 2026-12-12 · **Owner:** Ant Stanley · **Target:** portal

Deploy a single private, scale-to-zero AWS Lambda Managed Instances (GPU) inference service in `prod` (`inky-lambda-gpu-prod`, shared by `staging` in the same AWS account) running `inky-lambda` with `Inkling-2-Mini-Q4_K_M.gguf` and pre-compiled Inkling research corpus `.ikv` KV cartridges (`full_105` via Router v2 `IRX1` + Stacked Host-RAM Paged-KV, or `research_notes_684k.ikv` monolithic sparse), clamp `project-assessor-lambda` to a maximum of 1 concurrent execution, stream OpenAI SSE tokens live from `inky-lambda-gpu-prod` via AWS Lambda Response Streaming (`InvokeWithResponseStream`) through an in-process loopback IAM proxy directly into `nanus` `v0.1.0`, and implement Inkling 2 Mini's official `<|content_xml|>` / `<|content_invoke_tool_json|>` tool-calling wire translation in `../inky-lambda`.

---

## Motivation

Stage-2 project assessment (`services/project-assessor`, introduced in [`2026-12-10-projects_explorer_and_assessment_pipeline.md`](2026-12-10-projects_explorer_and_assessment_pipeline.md)) currently defaults to Anthropic Claude (`NANUS_PROVIDER=anthropic`) and passes only a truncated 400-path filename list of the Inkling research corpus in the prompt. Running repository assessment on Inkling 2 Mini itself requires scale-to-zero GPU compute with zero idle EC2 burn for sporadic submissions and daily refreshes, native access to the full 23,811-note (`16.74M`-token) Inkling research graph without quadratic prefill costs, and full streaming tool-calling compatibility with `nanus` `v0.1.0`.

Empirical AWS GPU benchmarks in `../inky-lambda` establish the compute and KV-cartridge foundation: on AWS Lambda Managed Instances with GPU (`g6e.xlarge`, NVIDIA L40S 48 GB at `2,520 MHz`, `MinExecutionEnvironments=0`), `inky-lambda` idles at `$0.41/mo`, undercuts 24/7 Spot EC2 by `67%–99.4%` below `77.4%` monthly utilization, and serves pre-compiled position-free `.ikv` cartridges archived in `s3://inky-lambda-models-977033859625-us-east-1/` at `84.4–88.0 tok/s` (`190 ms` cold-swap TTFT, `455 MiB` active KV+index VRAM via Stacked Host-RAM Paged-KV + Router v2 `IRX1`). Inspection of Thinking Machines' official `Inkling-2-Mini` `chat_template.jinja` and `nanus` `v0.1.0`'s `nanus-adapter-openai/src/wire.rs` confirms that `nanus` requires zero code changes when `../inky-lambda` translates Inkling 2 Mini's native `<|message_system|>tool_declare<|content_xml|>` / `<|content_invoke_tool_json|>` grammar to and from OpenAI `tools`/`tool_calls` and streams OpenAI SSE frames over AWS Lambda Response Streaming (`Lambda-Runtime-Function-Response-Mode: streaming`) directly through `project-assessor-lambda`'s loopback IAM proxy.

---

## Affected spec pages

> **Merge prerequisite:** [`2026-12-10-projects_explorer_and_assessment_pipeline.md`](2026-12-10-projects_explorer_and_assessment_pipeline.md) (`Status: Implemented`) must be merged into the canonical portal spec first (creating `08-project-assessment-pipeline.md`, `AssessmentRunSummary`, `PROJECT_ASSESS_MAX_CONCURRENCY`, and `services/project-assessor` anchors) before this change spec merges.

| Canonical page | Nature of change |
|---|---|
| [`.specs/architecture-principles.md`](../architecture-principles.md) | Add the shared private Lambda Managed GPU inference tier (`inky-lambda-gpu-prod`) and streaming loopback IAM OpenAI proxy (`services/project-assessor`) to `What goes where`, `Package roles`, and `Dependency graph` |
| [`.specs/portal/specs/00-overview.md`](../portal/specs/00-overview.md) | Add streaming Inkling 2 Mini GPU inference with mounted `.ikv` research cartridges to Goals and Detail pages, and narrow Non-goal #5 to public user-facing chat/search |
| [`.specs/portal/specs/01-domain-model.md`](../portal/specs/01-domain-model.md) | Add optional `inference_telemetry` (`AssessmentInferenceTelemetry`) to `AssessmentRunSummary` |
| [`.specs/portal/specs/02-cloud-topology-and-iac.md`](../portal/specs/02-cloud-topology-and-iac.md) | Add dedicated `PRIVATE_ISOLATED` LMI-GPU VPC + S3 VPC Gateway Endpoint, native CDK L2 `lambda.CapacityProvider` (`maxVCpuCount = 12`), `inky-lambda-gpu-prod` (`MaxExecutionEnvironments = 1`, `AcceleratorConfig`), same-account `staging -> prod` IAM sharing, and `infra/lib/inference-construct.ts` in `Implementation layout` |
| [`.specs/portal/specs/06-development.md`](../portal/specs/06-development.md) | Add `PROJECT_ASSESS_MAX_CONCURRENCY_GPU = 1` (GPU inference only; the general cap stays `3`), add declared GPU inference / memory-per-vCPU / cartridge LRU / streaming proxy limits, security boundary tests, and verification gates |
| [`.specs/portal/specs/08-project-assessment-pipeline.md`](2026-12-10-projects_explorer_and_assessment_pipeline.md) | Update Stage-2 `project-assessor-lambda` (bullets 1, 6, and 10, introduced by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`) to serialize effective concurrency to `1` under GPU inference via single SQS FIFO `MessageGroupId = "project-assess"` (per-project groups and concurrency `3` otherwise), wire the streaming loopback IAM proxy (`InvokeWithResponseStream`), extract Turn-1 `routing_query`, pin session cartridges, and record inference telemetry |
| [`.specs/portal/specs/canonical-types.schema.json`](../portal/specs/canonical-types.schema.json) | Add `$defs` for `InferenceCartridgeMode`, `InferenceToolFunctionCall`, `InferenceToolCall`, `InferencePoolTelemetry`, `InferenceInvocationRequest`, `InferenceStreamChunk`, `InferenceInvocationResponse`, and `AssessmentInferenceTelemetry`; extend `AssessmentRunSummary` with optional `inference_telemetry` |
| Adds `.specs/portal/specs/09-lambda-gpu-inference.md` | New canonical page specifying the AWS Lambda Managed Instances GPU topology, `.ikv` cartridge loading modes (`pool` and `monolithic`), `InvokeWithResponseStream` custom-runtime SSE streaming, official Inkling 2 Mini `<|content_xml|>` / `<|content_invoke_tool_json|>` wire contract, and `nanus` `v0.1.0` compatibility |

---

## Proposed changes

### `.specs/architecture-principles.md` → Two-tier hexagonal architecture → What goes where (Add)

> Append rows to the responsibility table:
>
> | Concern | Layer | Rules |
> |---|---|---|
> | Streaming loopback OpenAI-to-Lambda proxy inside Stage-2 assessor (`services/project-assessor/assessor/lambda_proxy.py`) | Assessment runtime adapter (`services/project-assessor`) | Binds strictly to `127.0.0.1` on an ephemeral port for the duration of one `nanus` run; translates `nanus` `POST /v1/chat/completions` (`stream: true`, `tools`) into IAM-signed `lambda:InvokeWithResponseStream` calls to `inky-lambda-gpu-prod`, emits SSE keepalives during cold wake, pipes live OpenAI SSE `PayloadChunk` frames directly to `nanus`, pins Turn-1 cartridge chunks across Turns 2..N, and supports synthetic-SSE fallback over inline `lambda:InvokeFunction` via env flag |
> | Private scale-to-zero Inkling 2 Mini GPU inference (`inky-lambda-gpu-prod`, external image built from `../inky-lambda`) | Managed GPU inference tier (`infra/lib/inference-construct.ts`) | Provisioned in `prod` (and shared by `staging` in the same AWS account) inside a dedicated `PRIVATE_ISOLATED` zero-inbound VPC with an S3 VPC Gateway Endpoint (`$0.00/GB`) and an egress-only internet gateway limited to the AWS API IPv6 block (function logs); loads `Inkling-2-Mini-Q4_K_M.gguf` and pre-compiled `.ikv` research corpus cartridges (`full_105` `IRX1` pool or `research_notes_684k.ikv` monolithic); streams OpenAI SSE token deltas live over `AWS_LAMBDA_RUNTIME_API` (`Lambda-Runtime-Function-Response-Mode: streaming`) with 100% read-only S3 IAM |

### `.specs/architecture-principles.md` → Repository layout → Package roles (Modify)

> Update the `services/project-assessor` and `infra` package-role bullets (following prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`):
>
> - **`services/project-assessor`** — Arm64 AWS Lambda container image bundling `git`, `okf-search` validation tooling, `nanus` `v0.1.0`, and an in-process `127.0.0.1` OpenAI SSE-to-Lambda streaming IAM proxy (`assessor/lambda_proxy.py`) that bridges `nanus` to `inky-lambda-gpu-prod` with Turn-1 cartridge chunk pinning. Runs inside an isolated Lambda Firecracker microVM per job (under GPU inference, serialized to 1 concurrent execution via SQS FIFO single `MessageGroupId = "project-assess"`), emits OKF v0.2 Markdown to S3 `corpus/notes/projects/<slug>.md`, and updates DynamoDB.
> - **`infra`** — AWS CDK TypeScript project additionally owning `infra/lib/inference-construct.ts`, which provisions the dedicated `PRIVATE_ISOLATED` LMI-GPU VPC, S3 VPC Gateway Endpoint, egress-only internet gateway for CloudWatch Logs over IPv6, native CDK L2 `lambda.CapacityProvider` (`maxVCpuCount = 12`), `inky-lambda-gpu-prod` (`MaxExecutionEnvironments = 1`, `AcceleratorConfig`), and same-account `staging -> prod` IAM sharing.

### `.specs/architecture-principles.md` → Dependency graph (Modify)

> Append the Stage-2 streaming GPU inference dataflow beneath the workspace dependency diagram:
>
> ```
>   project-assessor-lambda (arm64 CPU microVM, 3008 MiB RAM, 1 active via SQS FIFO MessageGroupId)
>     ├── nanus v0.1.0 (local repo tools, sandbox_mode = "workspace_write")
>     │     │ HTTP/1.1 POST http://127.0.0.1:<ephemeral>/v1/chat/completions (chunked SSE + tools)
>     │     ▼
>     └── lambda_proxy.py (in-process loopback streaming bridge)
>           │ AWS IAM SigV4 lambda:InvokeWithResponseStream (live SSE PayloadChunks)
>           ▼
>   inky-lambda-gpu-prod (x86_64 AWS Lambda Managed Instances GPU, shared by staging + prod)
>     ├── Dedicated PRIVATE_ISOLATED zero-inbound VPC + S3 VPC Gateway Endpoint ($0.00/GB) + egress-only IPv6 to CloudWatch Logs
>     │     └── Read-only: s3://inky-lambda-models-.../ (Inkling-2-Mini-Q4_K_M.gguf + full_105/ or monolithic/)
>     └── GPU VRAM (48 GB L40S or 24 GB A10G/L4) + /tmp NVMe LRU (<= 24 GiB) + Host RAM LRU (<= 14 GiB)
> ```
>
> Append rule:
> - `inky-lambda-gpu-prod` has zero inbound network routes, zero access to `CorpusDataBucket`, `WebAssetsBucket`, DynamoDB, SQS, or Secrets Manager, and strictly read-only S3 access to `InferenceModelBucket`.

---

### `.specs/portal/specs/00-overview.md` → Goals (Add)

> 8. **Scale-to-zero streaming Inkling 2 Mini GPU inference with corpus `.ikv` cartridges.** Serve Inkling 2 Mini (`Inkling-2-Mini-Q4_K_M.gguf`) inside a single private AWS Lambda Managed Instances (GPU) function in `prod` (shared by `staging` in the same AWS account), mounted with pre-compiled Inkling research corpus `.ikv` cartridges (`full_105` Macro-RAG pool via Router v2 `IRX1` and Stacked Host-RAM Paged-KV, or `research_notes_684k.ikv`), stream OpenAI SSE tokens live over AWS Lambda Response Streaming (`InvokeWithResponseStream`) directly into `nanus` `v0.1.0` inside `project-assessor-lambda`, and clamp `project-assessor-lambda` to 1 concurrent execution so the GPU server serves a single agent at a time at `$0.41/mo` idle cost.

### `.specs/portal/specs/00-overview.md` → Non-goals (Modify)

> Replace bullet 5 (`Vector embeddings, semantic/LLM chat, or server-side search query execution.`) with:
>
> - Public user-facing vector embeddings, semantic/LLM chat, or server-side search query execution. (Private internal Stage-2 assessment inference against mounted research cartridges runs asynchronously in the assessment pipeline and is never exposed to browsers.)

### `.specs/portal/specs/00-overview.md` → Detail pages (Add)

> Append row to the detail pages table:
>
> | Page | Topic |
> |---|---|
> | [09-lambda-gpu-inference.md](09-lambda-gpu-inference.md) | AWS Lambda Managed Instances GPU topology, `.ikv` cartridge loading (`pool` and `monolithic`), `InvokeWithResponseStream` SSE streaming, official Inkling 2 Mini XML/JSON tool-calling wire contract, and `nanus` `v0.1.0` loopback bridge |

---

### `.specs/portal/specs/01-domain-model.md` → Entities (Modify)

> Extend `AssessmentRunSummary` (added by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`) with one optional field:
>
> - `inference_telemetry` — optional `AssessmentInferenceTelemetry` recording Inkling 2 Mini GPU cartridge telemetry (`cartridge_mode`, `routed_chunks`, `total_turns`, `avg_ttft_ms`, `avg_decode_tok_s_x100`, `peak_active_vram_mib`) when Stage 2 executed against `inky-lambda-gpu-prod`. Uses exact integer units (`ms`, hundredths of `tok/s`, `MiB`) so Rust `AssessmentRunSummary` and `ProjectDetailResponse` preserve `#[derive(Eq)]` and `#[serde(deny_unknown_fields)]` parity with Valibot `v.strictObject`.

---

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Responsibilities (Add)

> Append items `6`–`8` (following item `5` added by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`):
>
> 6. In `prod` (`enableGpuInference = true`), provision a dedicated non-default VPC (`inkytinky-lmi-gpu-prod`, `10.78.0.0/16`) with multi-AZ `PRIVATE_ISOLATED` subnets (zero Internet Gateway, zero public IPv4 addresses, zero NAT Gateways), an S3 VPC Gateway Endpoint (`$0.00/GB`), an egress-only internet gateway for Managed Instances function logs (no hourly charge; both the route and the security group rule admit only `2600:1f70:8000::/39` on port 443, the published `us-east-1` block holding `logs.us-east-1.api.aws`, so there is no default route and no general internet egress), a zero-inbound GPU security group, a native CloudFormation/CDK L2 `lambda.CapacityProvider` (`inky-lambda-gpu-cp-prod`, `maxVCpuCount = 12`, `PropagateTags.explicit`, system log group), and the `inky-lambda-gpu-prod` container function (`$LATEST.PUBLISHED`, `AcceleratorMemorySize.GIB_48`, `PerExecutionEnvironmentMaxConcurrency = 1`, `MinExecutionEnvironments = 0`, `MaxExecutionEnvironments = 1`) without creating any Custom Resource Lambda, public URL, API Gateway route, or extra S3 bucket.
> 7. In `staging` (`enableGpuInference = false` with `sharedInferenceLambdaArn` configured within the same AWS account), wire `staging`'s `project-assessor-lambda` to invoke `prod`'s `inky-lambda-gpu-prod:$LATEST.PUBLISHED` via IAM `lambda:InvokeFunction`. Cross-account sharing is not enabled by default and would additionally require a resource-based policy (`lambda:AddPermission`) on `inky-lambda-gpu-prod:$LATEST.PUBLISHED`.
> 8. When GPU inference is active (`enableGpuInference` or `sharedInferenceLambdaArn`), serialize `project-assessor-lambda` to strictly 1 concurrent execution at a time by sending all `inkling-project-assess.fifo` jobs under a single constant `MessageGroupId = "project-assess"` (`batchSize: 1`, ESM `maxConcurrency = 2` matching AWS Lambda's SQS ESM minimum of `2` without reserved-concurrency throttling) so strictly one `nanus` agent executes at a time against the single GPU inference environment. Because a failed message blocks its whole FIFO group, the assessor shortens a failed message's visibility timeout to `30 s` (`sqs:ChangeMessageVisibility`) so one failing repository cannot stall every project for `1_080 s` per attempt. Without GPU inference, jobs keep `MessageGroupId = <slug>` and ESM `maxConcurrency = 3`, so projects run in parallel and fail independently. Toggling GPU inference while jobs are queued can briefly overlap old per-project groups with the single group; the proxy's `429` backoff absorbs this.

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → S3 bucket layout and lifecycle (Modify)

> Note the external read-only model and cartridge bucket:
>
> - External read-only bucket `InferenceModelBucket` (default `inky-lambda-models-977033859625-us-east-1`, referenced by exact name/ARN, not recreated by CDK) hosts `Inkling-2-Mini-Q4_K_M.gguf` and pre-compiled `.ikv` cartridges under `cartridges/inkling-research-graph/`. No temporary S3 staging bucket is provisioned because `InvokeWithResponseStream` streams tokens directly over IAM (`<= 200 MiB` response ceiling) and `nanus --context-mode managed` keeps request payloads (`~20–400 KiB`) well below Lambda's `6 MiB` request ceiling.

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Least-privilege IAM matrix (Add & Modify)

> Append the two GPU inference rows and update the `project-assessor-lambda` role row (added by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`) so `secretsmanager:GetSecretValue` is conditional on non-GPU mode and `lambda:InvokeFunction` is granted when GPU IAM inference is active:
>
> | Principal | Allowed AWS actions & exact resources | Explicitly withheld |
> |---|---|---|
> | `inky-lambda-cp-operator-prod` role | AWS managed policy `AWSLambdaManagedEC2ResourceOperator` (trust principal `lambda.amazonaws.com`) | Any S3, DynamoDB, SQS, or Secrets Manager access |
> | `inky-lambda-gpu-prod` execution role | `AWSLambdaBasicExecutionRole`, `AWSLambdaVPCAccessExecutionRole` (attached explicitly since `vpc` is bound on `CapacityProvider`, not `DockerImageFunction`); read-only `s3:ListBucket` on exact `arn:aws:s3:::<InferenceModelBucket>` and `s3:GetObject` on exact `arn:aws:s3:::<InferenceModelBucket>/*` | Any S3 write or delete on any bucket; any wildcard bucket ARN; any access to `CorpusDataBucket`, `WebAssetsBucket`, DynamoDB, SQS, Secrets Manager, or CloudFront |
> | `project-assessor-lambda` role *(Modify prerequisite row)* | Retain existing DynamoDB `ProjectsTable`, S3 `CorpusDataBucket` (`corpus/notes/projects/*` write + `index/*` read), and SQS `inkling-project-assess.fifo` permissions; when GPU IAM inference is active (`prod` or same-account `staging`), grant `lambda:InvokeFunction` (authorizing both `Invoke` and `InvokeWithResponseStream`) strictly on `inky-lambda-gpu-prod:$LATEST.PUBLISHED` and omit `secretsmanager:GetSecretValue` on `NANUS_LLM_SECRET_ARN` | Invoking any other Lambda function, direct VPC attachment to `inkytinky-lmi-gpu-prod`, reading `InferenceModelBucket` directly, and `secretsmanager:GetSecretValue` whenever GPU IAM inference is active |

### `.specs/portal/specs/02-cloud-topology-and-iac.md` → Implementation layout (Modify)

> Under `infra/lib/` add:
>
> ```
> ├── inference-construct.ts   Dedicated PRIVATE_ISOLATED LMI-GPU VPC, S3 Gateway Endpoint, Capacity Provider, inky-lambda-gpu-prod, and scaling config
> ```

---

### `.specs/portal/specs/06-development.md` → Concrete limits and bounds (Modify)

> In the `Project index, submission, and assessment pipeline limits` table (added by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`), update three rows:
>
> | Constant | Value | Units | Governs |
> |---|---|---|---|
> | `PROJECT_ASSESS_MEMORY_MIB` | `3_008` | MiB | Memory allocation for `project-assessor-lambda` (`crates/portal-types/src/limits.rs:198`, aligned with `PROJECT_ASSESS_LAMBDA_MEMORY_MIB = 3_008` in `infra/lib/config.ts:25` within the account `3,008 MiB` ceiling) |
> | `PROJECT_ASSESS_MAX_CONCURRENCY` | `3` | executions | SQS ESM `maxConcurrency` cap on concurrent Stage-2 executions without GPU inference (per-project FIFO groups) |
> | `PROJECT_ASSESS_MAX_CONCURRENCY_GPU` | `1` | invocations | Effective maximum concurrent Stage-2 `project-assessor-lambda` executions under GPU inference, enforced via SQS FIFO single constant `MessageGroupId = "project-assess"` + `batchSize = 1` (with ESM `ScalingConfig.MaximumConcurrency = 2`, AWS Lambda's SQS ESM floor, avoiding reserved-concurrency throttling) |
> | `ASSESS_RETRY_VISIBILITY_SECONDS` | `30` | seconds | Visibility timeout the assessor sets on a failed message under GPU inference, so it retries (or dead-letters) quickly instead of blocking the shared FIFO group |
> | `PROJECT_ASSESS_LEASE_SECONDS` | `1_800` | seconds | DynamoDB in-flight deduplication lease TTL on `PROJECT#<slug>` (`crates/portal-types/src/limits.rs:195,235`; raised from `1_200` to `1_800` so the lease strictly exceeds both `PROJECT_ASSESS_TIMEOUT_SECONDS = 900` and SQS FIFO `visibilityTimeout = 1_080`) |

### `.specs/portal/specs/06-development.md` → Concrete limits and bounds (Add)

> ### Lambda Managed GPU inference limits
>
> | Constant | Value | Units | Governs |
> |---|---|---|---|
> | `INFERENCE_GPU_MEMORY_MIB_G6E` | `24_576` | MiB | Container RAM for `inky-lambda-gpu-prod` on `g6e.xlarge` in `pool` mode (32 GiB host; leaves headroom for host OS and CUDA runtime while supporting `14 GiB` RAM chunk LRU) |
> | `INFERENCE_GPU_MEMORY_MIB_G6E_MONO` | `16_384` | MiB | Container RAM for `inky-lambda-gpu-prod` on `g6e.xlarge` in `monolithic` mode (`research_notes_684k.ikv` held in 48 GiB VRAM) |
> | `INFERENCE_GPU_MEMORY_MIB_24G` | `8_192` | MiB | Container RAM for `inky-lambda-gpu-prod` on `g5.xlarge` / `g6.xlarge` (16 GiB host) |
> | `INFERENCE_GPU_MEM_GIB_PER_VCPU_G6E` | `8.0` | GiB/vCPU | `ExecutionEnvironmentMemoryGiBPerVCpu` for `24,576 MiB` on 4-vCPU `g6e.xlarge` (required because the default `4.0` demands 6 vCPUs and fails Lambda API validation) |
> | `INFERENCE_GPU_MEM_GIB_PER_VCPU_24G` | `4.0` | GiB/vCPU | `ExecutionEnvironmentMemoryGiBPerVCpu` for `8,192 MiB` on 4-vCPU `g5.xlarge`/`g6.xlarge` and `16,384 MiB` on `g6e-mono` |
> | `INFERENCE_GPU_EPHEMERAL_MIB` | `32_768` | MiB | Ephemeral NVMe `/tmp` size (`32 GiB`; `remove_file` + `release_backing(false)` frees `~31.5 GiB` for `/tmp/pool/` after uploading `16.28 GiB` GGUF into VRAM) |
> | `INFERENCE_GPU_TIMEOUT_SECONDS` | `900` | seconds | Hard Lambda execution timeout per streaming inference invocation (15 minutes) |
> | `INFERENCE_GPU_MAX_CONCURRENCY_PER_ENV` | `1` | invocations | `PerExecutionEnvironmentMaxConcurrency` pinned to 1 so large cartridges execute via single-stream Lossless #3 Sparse or Stacked Host-RAM Paged-KV (`84–88 tok/s`) rather than dense multi-lane attention (`21 tok/s`) |
> | `INFERENCE_GPU_MIN_ENVS` | `0` | environments | Scale-to-zero minimum warm GPU execution environments (`$0.41/mo` idle) |
> | `INFERENCE_GPU_MAX_ENVS` | `1` | environments | Maximum horizontal GPU environments (strict 1:1 pairing with `PROJECT_ASSESS_MAX_CONCURRENCY_GPU = 1`, hard-capping active hardware to one single 4-vCPU `g6e.xlarge` and guaranteeing every turn of a `nanus` session hits the same warm GPU environment) |
> | `INFERENCE_GPU_MAX_VCPU` | `12` | vCPUs | Capacity Provider `maxVCpuCount` ceiling (minimum value accepted by `aws-cdk-lib@2.278.0` L2 `lambda.CapacityProvider`; `INFERENCE_GPU_MAX_ENVS = 1` enforces the hard 1-instance / 4-vCPU runtime cap) |
> | `INFERENCE_POOL_RAM_BUDGET_GIB` | `14.0` | GiB | Host RAM LRU cap for hot `.ikv` chunks on `24 GiB` `g6e.xlarge` container (`4.0 GiB` on `8 GiB` container); `--ram-pin` (`mlock`) is forbidden |
> | `INFERENCE_POOL_TMP_BUDGET_GIB` | `24.0` | GiB | Bounded `/tmp/pool/` NVMe LRU cache cap (evicts oldest non-anchor chunks before `s5cmd` download so `32 GiB` `/tmp` never fills) |
> | `INFERENCE_POOL_MAX_ACTIVE_TOKS` | `500_000` | tokens | Maximum combined anchor + routed dynamic chunk tokens active per request |
> | `INFERENCE_POOL_TOP_CHUNKS` | `2` | chunks | Maximum complementary dynamic chunks selected by Router v2 (`IRX1`) per session |
> | `INFERENCE_POOL_SLAB_PAGES` | `256` | pages | Stacked Host-RAM Paged-KV GPU LRU slab size (`272 MiB` slab, `455 MiB` total active KV+index VRAM) |
> | `INFERENCE_POOL_SPARSE_LEADERS` | `8` | leaders | Full-accuracy 8-leader sparse index scoring (`30/30` parity with Bulk-DMA across L40S, A10G, and L4) |
> | `INFERENCE_MAX_TOKENS_CEILING` | `16_384` | tokens | Maximum output tokens (`reasoning_content` + `content` + `tool_calls`) per single turn |
> | `INFERENCE_PROXY_MAX_BODY_BYTES` | `5_767_168` | bytes | Hard HTTP request body ceiling (`5.5 MiB`) accepted by the loopback proxy from `nanus`, keeping payloads strictly below AWS Lambda's `6 MiB` invoke payload limit |
> | `INFERENCE_PROXY_READ_TIMEOUT_SECONDS` | `840` | seconds | `boto3` Lambda invoke read timeout (accommodates `~74 s` cold GPU wake plus long streaming agent turns) |
> | `INFERENCE_PROXY_KEEPALIVE_SECONDS` | `15` | seconds | Interval for emitting SSE comment keepalives (`: keepalive\n\n`) on the loopback response while awaiting first GPU `PayloadChunk` (protects `nanus` from TTFB timeout during cold wake or `429` retry) |
> | `INFERENCE_PROXY_RETRY_MAX_SECONDS` | `120` | seconds | Maximum cumulative exponential backoff + jitter budget when retrying `TooManyRequestsException` (`429`) across shared `staging`/`prod` runs |
> | `INFERENCE_STREAM_FLUSH_TOKENS` | `4` | tokens | Maximum decoded text/thinking tokens coalesced per SSE `PayloadChunk` frame before flushing to `AWS_LAMBDA_RUNTIME_API` |
> | `NANUS_TIMEOUT_SECONDS_GPU` | `780` | seconds | Default `nanus` subprocess wall-clock ceiling (13 min) when `NANUS_INFERENCE_LAMBDA_ARN` is active (leaves `120 s` headroom for clone, validation, and S3/DynamoDB commit inside AWS on-demand Lambda's hard `900 s` timeout ceiling). `handler.py` lowers the budget further when clone steps run long, always reserving `45 s` (`ASSESS_COMMIT_RESERVE_SECONDS`) before the Lambda deadline so a timeout is recorded as a failed run |

### `.specs/portal/specs/06-development.md` → Security boundary test matrix (Add)

> | Surface | Positive test | Mandatory negative-space tests |
> |---|---|---|
> | Streaming loopback OpenAI-to-Lambda proxy (`services/project-assessor`) | `POST /v1/chat/completions` over `HTTP/1.1` invokes `inky-lambda-gpu-prod` via `invoke_with_response_stream`, emits `: keepalive\n\n` while awaiting first chunk, flushes live `PayloadChunk` SSE frames (`reasoning_content`, `content`, `tool_calls`, `usage`, `[DONE]`) to `nanus`, pins Turn-1 `pool.chunks` on Turn 2, explicitly projects allowed fields (dropping unsupported OpenAI extras), and re-encodes inline `invoke` JSON into synthetic SSE frames when `NANUS_INFERENCE_STREAMING=false` | Non-loopback bind rejected; request body `> 5.5 MiB` returns `413`; `InvokeComplete.ErrorCode` mid-stream emits an OpenAI SSE error frame and closes cleanly without leaking AWS credentials; malformed JSON returns `400` |
> | Inkling 2 Mini streaming tool-call codec (`../inky-lambda`) | Fixed invariant prefix `header_str` preserves `exact_hit = true` across Turns 2..N; tool declarations render with `<|message_system|>tool_declare<|content_xml|>`; `<|content_thinking|>` and `<|content_text|>` stream incrementally as SSE deltas while `<|content_invoke_tool_json|>` buffers until `<|end_message|>` and emits structured OpenAI `delta.tool_calls` with `finish_reason: "tool_calls"`; `role: "tool"` resolves `tool_call_id` to `<|message_tool|><fn><|content_text|>`; `usage.prompt_tokens` excludes `.ikv` prefix tokens | Malformed JSON inside `<|content_invoke_tool_json|>` emits structured error trailer (`Lambda-Runtime-Function-Error-Type`) without panicking; empty `content: ""` on tool-only assistant turns omits redundant `<|content_text|>` per official template; `tool_calls` count capped at `256` matching `nanus` `MAX_TOOL_CALLS` |
> | `InferenceConstruct` CDK template (`infra`) | Dedicated `PRIVATE_ISOLATED` VPC (`10.78.0.0/16`), S3 Gateway Endpoint, egress-only internet gateway routed only to `2600:1f70:8000::/39` on 443, zero-inbound GPU SG, native `AWS::Lambda::CapacityProvider` (`x86_64`, `MaxVCpuCount = 12`, `PropagateTags`, system log group), `$LATEST.PUBLISHED` GPU `AWS::Lambda::Function` (`AcceleratorConfig`, `MinExecutionEnvironments=0`, `MaxExecutionEnvironments=1`, `ExecutionEnvironmentMemoryGiBPerVCpu = 8.0` on `g6e.xlarge`), `ProjectAssessorLambda` serialized via single SQS FIFO `MessageGroupId = "project-assess"` (`batchSize: 1`, ESM `MaximumConcurrency = 2`, `900 s` on-demand timeout, `1_080 s` SQS visibility timeout, `NANUS_TIMEOUT_SECONDS = 780`), exact-bucket read-only S3 IAM, and same-account staging `lambda:InvokeFunction` grant without duplicate GPU resources | Zero Custom Resource Lambdas; zero ingress rules on LMI-GPU SG; zero Internet Gateways, zero NAT Gateways, zero public subnets; zero Function URLs or public endpoints; zero S3 write permissions or wildcard bucket ARNs on `inky-lambda-gpu-prod`; `secretsmanager:GetSecretValue` omitted on `ProjectAssessorLambda` in GPU IAM mode; `24 GiB` accelerator config rejected at synth time unless `inferenceHostPaged === true` and `inferenceCartridgeMode !== 'monolithic'`; built-in `nanusProvider` (e.g. `anthropic`) rejected when GPU IAM inference is active; `PROJECT_ASSESS_MAX_CONCURRENCY_GPU > 1` or `inferenceMaxEnvs > 1` rejected |

### `.specs/portal/specs/06-development.md` → Verification gates (Add)

> | Scope | Command | Purpose |
> |---|---|---|
> | Streaming loopback proxy tests | `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s services/project-assessor/tests -v` | Verifies `InvokeWithResponseStream` SSE passthrough, HTTP/1.1 chunked framing, `: keepalive\n\n` emission, synthetic-SSE buffered fallback, `tools`/`tool_calls` streaming, `5.5 MiB` body cap, field projection, `routing_query` extraction, and Turn-1 cartridge pinning offline |
> | Upstream `inky-lambda` unit & contract tests | `cargo test` in `../inky-lambda` | Verifies official `chat_template.jinja` parity (`<|content_xml|>` + `<|content_invoke_tool_json|>` + `tool_call_id` name resolution + invariant prefix framing), `usage.prompt_tokens` suffix-only accounting, HTTP/1.1 chunked `Lambda-Runtime-Function-Response-Mode: streaming` SSE encoder with error trailers, `INKY_MODE=pool` parsing, and bounded `/tmp/pool/` LRU eviction |

---

### `.specs/portal/specs/08-project-assessment-pipeline.md` → Stage-2 Assessment MicroVM (Modify)

> Update bullets **1**, **6**, and **10** of Stage-2 (`project-assessor-lambda`, introduced by prerequisite `2026-12-10-projects_explorer_and_assessment_pipeline.md`) to enforce single-agent serialization, live streaming GPU inference, and strict telemetry persistence:
>
> - **Bullet 1 (SQS FIFO Serialization & Timeout):** Under GPU inference, serialize `project-assessor-lambda` to strictly 1 active execution at a time by sending all `inkling-project-assess.fifo` dispatches with single constant `MessageGroupId = "project-assess"` (`batchSize: 1`, ESM `maxConcurrency: 2` matching AWS Lambda's SQS ESM floor of `2`), guaranteeing that only one `nanus` agent executes at a time per environment against the single GPU inference server, and release failed messages after `30 s` so they do not stall the shared group. Otherwise keep `MessageGroupId = <slug>` and `maxConcurrency: 3`. Keep `project-assessor-lambda` at AWS on-demand Lambda's `900 s` maximum timeout (`visibilityTimeout = 1_080 s`).
> - **Bullet 6 (`nanus` execution via streaming loopback proxy):**
>   - When `NANUS_INFERENCE_LAMBDA_ARN` is configured alongside `NANUS_PROVIDER=inkling-2-mini`, `NANUS_BASE_URL` may be omitted in static config. `handler.py` extracts a bounded Turn-1 `routing_query` (`<= 2 KiB` from the cloned repository slug, `README.md` title/lead, and top-level filenames, all flattened to printable single-line text because repository content is untrusted), starts the in-process HTTP/1.1 streaming loopback proxy (`assessor/lambda_proxy.py`) on `http://127.0.0.1:<ephemeral_port>/v1` before spawning `nanus`, injects that ephemeral loopback URL into `[providers.inkling-2-mini].base_url` (with `context_budget = 65536`, `stream_usage = true`, and default subprocess timeout `NANUS_TIMEOUT_SECONDS_GPU = 780`), and skips Secrets Manager lookup (`NANUS_LLM_SECRET_ARN` is neither granted nor required for IAM-backed inference).
>   - Each `POST /v1/chat/completions` turn from `nanus` projects allowed fields into `InferenceInvocationRequest` and calls `boto3.client("lambda").invoke_with_response_stream(...)` against `inky-lambda-gpu-prod:$LATEST.PUBLISHED`. While awaiting the first `PayloadChunk` (covering `~74 s` cold GPU wake or bounded `429` retry), `lambda_proxy.py` flushes `HTTP/1.1 200 OK` + `Content-Type: text/event-stream` immediately and emits `: keepalive\n\n` SSE comments every `15 s`. Once tokens flow, `lambda_proxy.py` flushes each SSE `PayloadChunk` directly onto the chunked HTTP/1.1 response so `nanus`'s `StreamAccumulator` receives live `reasoning_content`, `content`, and `tool_calls` deltas without end-of-turn buffering. (When `NANUS_INFERENCE_STREAMING=false`, `lambda_proxy.py` invokes inline `lambda:InvokeFunction` over the same IAM permission and re-encodes the `InferenceInvocationResponse` JSON into synthetic OpenAI SSE chunks + `[DONE]`.)
>   - Turn 1 passes `session_id = run_id` and `routing_query`. Because `project-assessor-lambda` is serialized to 1 active execution in GPU mode via SQS FIFO single `MessageGroupId = "project-assess"` and `inky-lambda-gpu-prod` is clamped to `MaxExecutionEnvironments = 1`, Turns 2..N of the same `run_id` land on the same warm GPU environment; `lambda_proxy.py` extracts `pool.chunks` from the final Turn-1 SSE telemetry chunk and passes `pinned_chunks` on Turns 2..N for `0 ms` VRAM prefix hits.
> - **Bullet 10 (DynamoDB commit and telemetry):** On completion or failure, `handler.py` shuts down the loopback proxy in its `finally` block and records optional `inference_telemetry` (`cartridge_mode`, `routed_chunks`, `total_turns`, `avg_ttft_ms`, `avg_decode_tok_s_x100`, `peak_active_vram_mib`) on the `ASSESSMENT#<slug>` DynamoDB run record (`AssessmentRunSummary`), parsed identically by `portal-types`, `portal-aws`, and `apps/web`.

---

### Adds `.specs/portal/specs/09-lambda-gpu-inference.md` (New canonical page)

> On merge, create `.specs/portal/specs/09-lambda-gpu-inference.md` with standard canonical header metadata (`**Status:** Draft · **Date:** YYYY-MM-DD · **Owner:** Ant Stanley · **Scope:** portal`) and closing `## Assumptions and open questions` section, containing:
>
> 1. **Responsibilities:** Own the single private AWS Lambda Managed Instances (GPU) inference deployment in `prod` (`inky-lambda-gpu-prod`, shared by `staging` in the same AWS account), Inkling research corpus `.ikv` cartridge loading (`pool` and `monolithic` modes), live AWS Lambda Response Streaming (`InvokeWithResponseStream`) SSE token delivery, the loopback OpenAI-to-Lambda streaming bridge inside `services/project-assessor`, and the official Inkling 2 Mini XML/JSON tool-calling wire contract with `../inky-lambda`. This subsystem does not expose a public chat endpoint, does not provision auxiliary S3 buckets, and does not repack `.ikv` cartridges automatically.
>
> 2. **AWS Lambda Managed Instances (GPU) Topology (Shared Across Same-Account `prod` and `staging`):**
>
> ```
>   prod: project-assessor-lambda (FIFO 1-active) ──┐
>     └─ nanus v0.1.0 ◄─SSE 127.0.0.1─► lambda_proxy.py│
>                                                      ├─► IAM SigV4 lambda:InvokeWithResponseStream
>   staging: project-assessor-lambda (FIFO 1-active)┘   (same AWS account, live OpenAI SSE <= 200 MiB)
>                                                      │
>                                                      ▼
>   ┌────────────────────────────────────────────────────────────────────────────┐
>   │ Dedicated VPC (prod): inkytinky-lmi-gpu-prod (10.78.0.0/16, multi-AZ)      │
>   │   Subnets: PRIVATE_ISOLATED (0 IGW, 0 public IPv4, 0 NAT GW)               │
>   │   Security Group: 0 inbound rules · outbound S3 + CloudWatch Logs only     │
>   │   S3 VPC Gateway Endpoint ($0.00/GB model & cartridge pulls)               │
>   │                                                                            │
>   │   Capacity Provider: inky-lambda-gpu-cp-prod (native AWS::Lambda::CapacityProvider)
>   │     Architectures: [x86_64] · AllowedInstanceTypes: [g6e.xlarge]           │
>   │     ScalingMode: Auto · MaxVCpuCount: 12 (runtime cap: 1 env = 4 vCPUs)    │
>   │                                                                            │
>   │   Function: inky-lambda-gpu-prod:$LATEST.PUBLISHED (native CDK L2)         │
>   │     Image: <acct>.dkr.ecr.us-east-1.amazonaws.com/inky-lambda:<tag> (+SOCI)│
>   │     GPU: 48 GiB L40S (or 24 GiB A10G/L4 with --host-paged)                 │
>   │     RAM: 24576 MiB (MemGiBPerVCpu: 8.0) · /tmp NVMe: 32768 MiB · 900 s     │
>   │     PerExecutionEnvironmentMaxConcurrency: 1                               │
>   │     Scaling: MinExecutionEnvironments = 0, MaxExecutionEnvironments = 1    │
>   │     Response Mode: Lambda-Runtime-Function-Response-Mode: streaming (SSE)  │
>   └───────────────────────────────┬────────────────────────────────────────────┘
>                                   │ s5cmd read-only ($0.00/GB)
>                                   ▼
>   s3://inky-lambda-models-<acct>-<region>/
>     ├── Inkling-2-Mini-Q4_K_M.gguf                               (16.3 GiB)
>     └── cartridges/inkling-research-graph/
>           ├── full_105/ (router.idx 30.8 MiB + core_curated.ikv 819 MiB + 104 .ikv)
>           └── monolithic/research_notes_684k.ikv                 (5.6 GiB, 684K curated)
> ```
>
> 3. **Hardware Sizing Matrix (Grounded in `../inky-lambda` Live AWS Benchmarks):**
>
> | Profile | Instance Type | GPU VRAM | Container RAM (`MemGiB/vCPU`) | `INKY_CARTRIDGE_MODE` | Active KV+Idx VRAM | Measured Decode | Cold Wake (`s5cmd` + VRAM) | Active Rate / Idle |
> |---|---|---|---|---|---:|---:|---:|---|
> | **Primary (`g6e-pool`)** | `g6e.xlarge` | 48 GiB L40S (`sm_89`) | `24,576 MiB` (`8.0`) | `pool` (`--host-paged --slab-pages 256 --sparse-leaders 8`) | `454.5 MiB` | `84.4 tok/s` | `~74 s` (model + `router.idx` + `core_curated.ikv`) | `$2.04/hr` / `$0.41/mo` |
> | **Curated Monolithic (`g6e-mono`)** | `g6e.xlarge` | 48 GiB L40S (`sm_89`) | `16,384 MiB` (`4.0`) | `monolithic` (`research_notes_684k.ikv`, Lossless #3 Sparse) | `5.73 GiB` | `88.0 tok/s` | `~76 s` (model + `5.6 GiB` `.ikv`) | `$2.04/hr` / `$0.41/mo` |
> | **Cost-Optimized 24 GB (`g5-pool` / `g6-pool`)** | `g5.xlarge` (A10G) or `g6.xlarge` (L4) | 24 GiB (`sm_86` / `sm_89`) | `8,192 MiB` (`4.0`) | `pool` (`--host-paged --slab-pages 256 --sparse-leaders 8`, mandatory on 24 GB) | `458.4 MiB` (`~4.7 GiB` spare) | `61.2 tok/s` (A10G) / `42.5 tok/s` (L4) | `~74 s` | `$1.10/hr` (A10G) / `$0.88/hr` (L4) / `$0.41/mo` |
>
> - **Hard `ExecutionEnvironmentMemoryGiBPerVCpu` invariant:** `g6e.xlarge` has 4 vCPUs / 32 GiB RAM; configuring `MemorySize = 24576` with the Lambda default `4.0` GiB/vCPU requires 6 vCPUs and fails Lambda API validation. CDK sets `ExecutionEnvironmentMemoryGiBPerVCpu = 8.0` for `g6e-pool` (`24,576 MiB`) and `4.0` for `g6e-mono` (`16,384 MiB`) and `g5`/`g6` (`8,192 MiB`).
> - **Hard 24 GB VRAM invariant:** All-VRAM Bulk-DMA `k=2` OOMs on 24 GB A10G/L4 (`3.49 GiB` transient `reserve()` spike exceeding `22.05 GiB` usable VRAM). CDK enforces `inferenceHostPaged === true` and `inferenceCartridgeMode !== 'monolithic'` whenever `inferenceAcceleratorGib <= 24`.
> - **Hard `/tmp` invariant:** `run_lambda_pool_runtime()` must explicitly call `std::fs::remove_file(&local_path)` and `eng.g.release_backing(false)` immediately after `Engine::load_with(...)` uploads GGUF weights into GPU VRAM (`~31.5 GiB` reclaimed). In `pool` mode, `/tmp/pool/` holds `router.idx` (`30.8 MiB`), `core_curated.ikv` (`819.0 MiB`, pinned), and an LRU cache of downloaded dynamic chunks bounded strictly at `24.0 GiB` (evicting coldest non-pinned chunks before `s5cmd cp` downloads a miss, bypassing `ensure_ikv_local`'s unbounded `/tmp/ikv_<hash>.ikv` path).
> - **Hard cgroup RAM & page-pinning invariant:** `--ram-pin` (`mlock`) is forbidden inside Lambda Managed Instances containers to avoid cgroup page-lock OOMs. Note that `--host-paged` (`cuMemHostRegister_v2(..., CU_MEMHOSTREGISTER_DEVICEMAP)`) also pins its registered host-RAM chunk buffer via kernel `pin_user_pages` and was benchmarked on EC2 Spot rather than inside LMI-GPU cgroups; Phase 1 smoke verification validates `cuMemHostRegister_v2` inside `inky-lambda-gpu-prod` (`14 GiB` on `g6e-pool`, `4 GiB` on 24 GB profiles). If LMI-GPU enforces a lower `RLIMIT_MEMLOCK` / cgroup pin cap, `g6e-pool` falls back cleanly to `INKY_HOST_PAGED=0` (Bulk-DMA with pageable host RAM + `64 MiB` pinned staging ring, `~3.7–4.0 GiB` VRAM, comfortably fitting inside the 48 GiB L40S).
>
> 4. **Cartridge Loading, Prefix Framing & Live Streaming Lifecycle (`pool` mode):**
>
> ```
>   Container Cold Init (once per GPU environment)
>     1. s5cmd cp Inkling-2-Mini-Q4_K_M.gguf -> /tmp/model.gguf
>        -> Engine::load_with(...) -> remove_file(/tmp/model.gguf) + eng.g.release_backing(false)
>     2. s5cmd cp router.idx + core_curated.ikv -> /tmp/pool/
>     3. Load RouterV2::load_binary(router.idx) (~174 ms) + to_manifest() and pin core_curated.ikv (819 MiB, 91K tok)
>     4. Enter AWS_LAMBDA_RUNTIME_API /next loop (PerExecutionEnvironmentMaxConcurrency = 1)
>
>   Invariant Cartridge Prefix Framing (preserves vram_header_key exact_hit across Turns 2..N)
>     [Position 0..H]   Fixed header_str:
>                         <|message_system|><|content_text|>Thinking effort level: <effort><|end_message|>
>                         <|message_system|><|content_text|>
>     [Position H..P]   Mounted BOS-stripped .ikv chunks: [core_curated, chunk_1, chunk_2?]
>                       (In monolithic mode, inspect .ikv bos_stripped header: prepend header_str only if bos_stripped > 0)
>     [Position P..]    Per-turn conversation suffix (counted in usage.prompt_tokens):
>                         <|end_message|>
>                         <|message_system|>tool_declare<|content_xml|>[...]<|end_message|>  (when tools non-empty)
>                         <rendered multi-turn messages[] without duplicate effort header>
>
>   Turn 1 of nanus Assessment Run (run_id = R, pinned_chunks = null, stream = true)
>     1. RouterV2 scores routing_query against 23,811 notes (< 2 ms) -> selects 0..2 dynamic chunks
>     2. Bounded /tmp/pool/ LRU resolver ensures missing chunks are fetched via s5cmd cp (<= 24 GiB /tmp)
>        before calling RamCartridgePool::mount_chunks_paged() (Tier 1 VRAM 0 ms -> Tier 2a RAM LRU <= 14 GiB ~190 ms
>        -> Tier 2b /tmp NVMe LRU ~1.3 s -> Tier 3 S3 VPC Gateway s5cmd ~1.0-1.5 s)
>     3. Mount [core_curated, chunk_1, chunk_2?] via --host-paged (--slab-pages 256 --sparse-leaders 8)
>     4. Render tools + messages with official Inkling 2 Mini chat_template.jinja suffix -> prefill suffix only
>     5. Open HTTP/1.1 chunked POST /2018-06-01/runtime/invocation/{req_id}/response with:
>          Lambda-Runtime-Function-Response-Mode: streaming
>          Transfer-Encoding: chunked
>          Content-Type: text/event-stream
>          Trailer: Lambda-Runtime-Function-Error-Type, Lambda-Runtime-Function-Error-Body
>     6. Inside GPU decode loop (84.4 tok/s):
>        - <|content_thinking|> spans -> flush OpenAI SSE delta.reasoning_content every <= 4 tokens
>        - <|content_text|> spans     -> flush OpenAI SSE delta.content every <= 4 tokens
>        - <|content_invoke_tool_json|> spans -> buffer until <|end_message|>, parse {"name","args"},
>          emit OpenAI SSE delta.tool_calls chunk
>     7. At <|content_model_end_sampling|> / eos / max_tokens:
>        - Emit terminal choice chunk (finish_reason: stop | tool_calls | length)
>        - Emit final usage + pool telemetry SSE chunk:
>            usage.prefix_tokens = P (mounted .ikv tokens),
>            usage.prompt_tokens = conversation suffix tokens only (EXCLUDING P),
>            usage.total_tokens  = usage.prompt_tokens + usage.completion_tokens
>          (keeps nanus --context-mode managed context_budget=65536 accurate on Turn 1)
>        - Emit "data: [DONE]\n\n" and terminate HTTP chunked stream ("0\r\n\r\n" + error trailers if failed)
>
>   Turns 2..N of nanus Assessment Run (run_id = R, pinned_chunks = [chunk_1, ...], stream = true)
>     1. Skip re-routing; bind pinned_chunks directly -> 0 ms VRAM prefix hit (guaranteed same warm GPU env)
>     2. Prefill conversation messages + tool outputs after mounted prefix -> stream live SSE tokens to nanus
> ```
>
> 5. **Official Inkling 2 Mini Tool-Calling Grammar, Wire Types & `nanus` `v0.1.0` Validation:**
>    Wire payloads are governed by `canonical-types.schema.json` `$defs`: `InferenceCartridgeMode` (`pool` | `monolithic` | `none`), `InferenceInvocationRequest`, `InferenceStreamChunk` (carrying `InferenceToolCall` / `InferenceToolFunctionCall` deltas and terminal `InferencePoolTelemetry`), `InferenceInvocationResponse` (non-streaming fallback), and `AssessmentInferenceTelemetry`. Grammar verified directly against `https://huggingface.co/thinkingmachines/Inkling-2-Mini/raw/main/chat_template.jinja` and `nanus` `v0.1.0` (`crates/nanus-adapter-openai/src/wire.rs`):
>
>    | Turn Element | Official Inkling 2 Mini Token Sequence (`chat_template.jinja`) | Mapping to OpenAI SSE / `nanus` `v0.1.0` |
>    |---|---|---|
>    | Tool catalog declaration (when `tools` non-empty) | `<|message_system|>tool_declare<|content_xml|>[{"description":"...","name":"...","parameters":{...},"type":"function"}]<|end_message|>` (key-sorted compact JSON) | Rendered from `request.tools[]` sent by `nanus` `encode_tools` (`12` schemas: `7` repo tools + `5` goal tools) |
>    | Thinking effort header | `<|message_system|><|content_text|>Thinking effort level: <0\|0.1\|0.2\|0.7\|0.9\|0.99><|end_message|>` | Placed in invariant prefix `header_str` when cartridges are mounted (or before first non-system message when `cartridge_mode == "none"`); mapped from `reasoning_effort` (`none`..`xhigh`, default `low` = `0.2`) |
>    | System / User message | `<|message_system\|user|><|content_text|><text><|end_message|>` | Mapped from `role: "system"` / `"developer"` / `"user"` |
>    | Model reasoning trace | `<|message_model|><|content_thinking|><thought><|end_message|>` | Streamed live as SSE `delta.reasoning_content` (`nanus` `LlmEvent::ReasoningDelta`; intentionally not replayed by `nanus` on subsequent turns) |
>    | Model text content | `<|message_model|><|content_text|><text><|end_message|>` (omitted on replay when `content == ""` and `tool_calls` is non-empty) | Streamed live as SSE `delta.content` (`nanus` `LlmEvent::TextDelta`) |
>    | Model tool invocation | `<|message_model|><fn_name><|content_invoke_tool_json|>{"name":"<fn_name>","args":{<sorted_keys>}}<|end_message|>` | On output: buffer until `<|end_message|>`, parse JSON, extract `name`, stringify `args` into `function.arguments`, synthesize `id = "call_<turn>_<idx>"`, emit SSE `delta.tool_calls` with `index`, and close with `finish_reason = "tool_calls"`. On replay: parse OpenAI `function.arguments` JSON string into an object and serialize with sorted keys under `"args"`. |
>    | End of model turn | `<|content_model_end_sampling|>` | Terminates decode (`eos`) and closes assistant turns on replay |
>    | Tool result turn | `<|message_tool|><fn_name><|content_text|><output><|end_message|>` | Mapped from `role: "tool"`; resolves `<fn_name>` by matching `message.tool_call_id` against prior assistant `tool_calls[].id` (because `nanus` omits `name` on `role: "tool"`) |
>
>    **Validated `nanus` `v0.1.0` compatibility:** `nanus` requires **zero modifications**. Its `[providers.inkling-2-mini]` (`type = "openai-chat-completions"`) adapter sends standard OpenAI `messages` + `tools` + `stream: true` and its `StreamAccumulator` consumes live HTTP/1.1 chunked SSE frames forwarded by `lambda_proxy.py` from `InvokeWithResponseStream` (ignoring `: keepalive\n\n` SSE comment lines per WHATWG SSE).

---

## Type changes

```json
{
  "$comment": "Fragment for 2026-12-12-lambda_managed_gpu_inference_and_cartridges. Folds into .specs/portal/specs/canonical-types.schema.json after prerequisite 2026-12-10-projects_explorer_and_assessment_pipeline merges (which defines ProjectSlug, AssessmentTrigger, ProjectStatus, and the base AssessmentRunSummary).",
  "$defs": {
    "InferenceCartridgeMode": {
      "description": "Cartridge loading strategy inside inky-lambda-gpu-prod.",
      "type": "string",
      "enum": ["pool", "monolithic", "none"]
    },
    "InferenceToolFunctionCall": {
      "description": "Function name and serialized JSON arguments emitted by Inkling 2 Mini for one tool call.",
      "type": "object",
      "required": ["name", "arguments"],
      "additionalProperties": false,
      "properties": {
        "name": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "arguments": { "type": "string" }
      }
    },
    "InferenceToolCall": {
      "description": "OpenAI-compatible tool call item parsed from Inkling 2 Mini's <|content_invoke_tool_json|> block.",
      "type": "object",
      "required": ["id", "type", "function"],
      "additionalProperties": false,
      "properties": {
        "index": { "type": "integer", "minimum": 0, "maximum": 255 },
        "id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "type": { "type": "string", "const": "function" },
        "function": { "$ref": "#/$defs/InferenceToolFunctionCall" }
      }
    },
    "InferencePoolTelemetry": {
      "description": "Per-turn Router v2 and KV-cartridge memory telemetry emitted in the terminal SSE chunk or non-streaming JSON response.",
      "type": "object",
      "required": ["cartridge_mode", "chunks", "vram_hit", "ttft_ms", "decode_tok_s", "active_vram_mib"],
      "additionalProperties": false,
      "properties": {
        "cartridge_mode": { "$ref": "#/$defs/InferenceCartridgeMode" },
        "tier": { "type": "string" },
        "chunks": {
          "type": "array",
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
          "maxItems": 8
        },
        "vram_hit": {
          "type": "string",
          "enum": ["full", "partial", "cold", "slab_hit", "paged", "pinned", "none"]
        },
        "route_ms": { "type": "number", "minimum": 0 },
        "s3_fetch_ms": { "type": "number", "minimum": 0 },
        "dma_ms": { "type": "number", "minimum": 0 },
        "prefill_ms": { "type": "number", "minimum": 0 },
        "ttft_ms": { "type": "number", "minimum": 0 },
        "decode_tok_s": { "type": "number", "minimum": 0 },
        "active_vram_mib": { "type": "number", "minimum": 0 },
        "dec_slab_hit_pct": { "type": "number", "minimum": 0, "maximum": 100 }
      }
    },
    "InferenceInvocationRequest": {
      "description": "Explicitly projected payload sent by services/project-assessor/assessor/lambda_proxy.py to inky-lambda-gpu-prod via InvokeWithResponseStream (or buffered Invoke fallback). Unsupported OpenAI fields from nanus are dropped during projection.",
      "type": "object",
      "required": ["messages"],
      "additionalProperties": false,
      "properties": {
        "stream": { "type": "boolean", "default": true },
        "stream_options": {
          "type": "object",
          "additionalProperties": false,
          "properties": {
            "include_usage": { "type": "boolean" }
          }
        },
        "inky_response_format": {
          "description": "Selects OpenAI chat-completion framing or raw debug JSON (named inky_response_format to avoid colliding with OpenAI's object-typed response_format).",
          "type": "string",
          "enum": ["openai_chat", "raw"]
        },
        "turn": { "type": "integer", "minimum": 1, "maximum": 512 },
        "model": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "messages": {
          "type": "array",
          "minItems": 1,
          "items": { "type": "object" }
        },
        "tools": {
          "type": "array",
          "maxItems": 64,
          "items": { "type": "object" }
        },
        "max_tokens": { "type": "integer", "minimum": 1, "maximum": 16384 },
        "temperature": { "type": "number", "minimum": 0, "maximum": 2 },
        "top_p": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 },
        "reasoning_effort": { "type": "string", "enum": ["none", "minimal", "low", "medium", "high", "xhigh"] },
        "include_thinking": { "type": "boolean" },
        "session_id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "routing_query": { "type": "string", "maxLength": 8192 },
        "pinned_chunks": {
          "type": "array",
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
          "maxItems": 4
        },
        "use_prefix": { "type": "boolean" }
      }
    },
    "InferenceStreamChunk": {
      "description": "One OpenAI chat.completion.chunk SSE JSON payload streamed live from inky-lambda-gpu-prod over InvokeWithResponseStream.",
      "type": "object",
      "required": ["id", "object", "model", "choices"],
      "additionalProperties": true,
      "properties": {
        "id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "object": { "type": "string", "const": "chat.completion.chunk" },
        "model": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "choices": {
          "type": "array",
          "maxItems": 1,
          "items": {
            "type": "object",
            "required": ["index", "delta"],
            "properties": {
              "index": { "type": "integer", "const": 0 },
              "delta": {
                "type": "object",
                "properties": {
                  "role": { "type": "string", "const": "assistant" },
                  "content": { "type": "string" },
                  "reasoning_content": { "type": "string" },
                  "tool_calls": {
                    "type": "array",
                    "maxItems": 256,
                    "items": { "$ref": "#/$defs/InferenceToolCall" }
                  }
                }
              },
              "finish_reason": { "type": ["string", "null"], "enum": ["stop", "tool_calls", "length", null] }
            }
          }
        },
        "usage": {
          "description": "Token counts for the turn. prompt_tokens counts conversation suffix tokens ONLY (excluding mounted .ikv cartridge tokens) and total_tokens equals prompt_tokens + completion_tokens so nanus --context-mode managed does not miscount mounted cartridges against context_budget.",
          "type": "object",
          "required": ["prompt_tokens", "completion_tokens", "total_tokens"],
          "properties": {
            "prefix_tokens": { "type": "integer", "minimum": 0 },
            "prompt_tokens": { "type": "integer", "minimum": 0 },
            "completion_tokens": { "type": "integer", "minimum": 0 },
            "total_tokens": { "type": "integer", "minimum": 0 }
          }
        },
        "pool": { "$ref": "#/$defs/InferencePoolTelemetry" }
      }
    },
    "InferenceInvocationResponse": {
      "description": "Non-streaming inline OpenAI chat completion JSON returned by inky-lambda-gpu-prod when stream is false (manual CLI smoke tests or buffered fallback).",
      "type": "object",
      "required": ["object", "model", "choices", "usage"],
      "additionalProperties": true,
      "properties": {
        "id": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "object": { "type": "string", "const": "chat.completion" },
        "model": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
        "choices": {
          "type": "array",
          "minItems": 1,
          "maxItems": 1,
          "items": {
            "type": "object",
            "required": ["index", "message", "finish_reason"],
            "properties": {
              "index": { "type": "integer", "const": 0 },
              "message": {
                "type": "object",
                "required": ["role", "content"],
                "properties": {
                  "role": { "type": "string", "const": "assistant" },
                  "content": { "type": "string" },
                  "reasoning_content": { "type": "string" },
                  "tool_calls": {
                    "type": "array",
                    "maxItems": 256,
                    "items": { "$ref": "#/$defs/InferenceToolCall" }
                  }
                }
              },
              "finish_reason": { "type": "string", "enum": ["stop", "tool_calls", "length"] }
            }
          }
        },
        "usage": {
          "description": "Token counts for the turn. prompt_tokens counts conversation suffix tokens ONLY (excluding mounted .ikv cartridge tokens) and total_tokens equals prompt_tokens + completion_tokens.",
          "type": "object",
          "required": ["prompt_tokens", "completion_tokens", "total_tokens"],
          "properties": {
            "prefix_tokens": { "type": "integer", "minimum": 0 },
            "prompt_tokens": { "type": "integer", "minimum": 0 },
            "completion_tokens": { "type": "integer", "minimum": 0 },
            "total_tokens": { "type": "integer", "minimum": 0 }
          }
        },
        "pool": { "$ref": "#/$defs/InferencePoolTelemetry" }
      }
    },
    "AssessmentInferenceTelemetry": {
      "description": "Optional aggregate Inkling 2 Mini GPU telemetry persisted on AssessmentRunSummary when Stage 2 runs against inky-lambda-gpu-prod. Uses integer units to preserve Rust Eq derivation on AssessmentRunSummary and ProjectDetailResponse.",
      "type": "object",
      "required": ["cartridge_mode", "routed_chunks", "total_turns"],
      "additionalProperties": false,
      "properties": {
        "cartridge_mode": { "$ref": "#/$defs/InferenceCartridgeMode" },
        "routed_chunks": {
          "type": "array",
          "items": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/NonEmptyString" },
          "maxItems": 8
        },
        "total_turns": { "type": "integer", "minimum": 1 },
        "avg_ttft_ms": { "type": "integer", "minimum": 0 },
        "avg_decode_tok_s_x100": {
          "description": "Mean decode throughput in hundredths of tokens per second (e.g., 8440 represents 84.40 tok/s).",
          "type": "integer",
          "minimum": 0
        },
        "peak_active_vram_mib": { "type": "integer", "minimum": 0 }
      }
    },
    "AssessmentRunSummary": {
      "description": "Modified entity (extending 2026-12-10-projects_explorer_and_assessment_pipeline): audit summary of one verification or nanus assessment execution for a project, adding optional inference_telemetry.",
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
        "completed_at": { "$ref": "https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/Timestamp" },
        "inference_telemetry": { "$ref": "#/$defs/AssessmentInferenceTelemetry" }
      }
    }
  }
}
```

---

## Implementation notes

Execution order across `../inky-lambda` (upstream GPU runtime) and `inkytinky` (portal infrastructure, Rust/TS DTOs, and Stage-2 assessor):

### Phase 1 — Upstream `../inky-lambda` Runtime Extensions
1. **Wire `INKY_MODE=pool` into Lambda Runtime (`../inky-lambda/src/lambda.rs:757`):**
   - Extract/export `pub(crate)` pool-loading helpers from `../inky-lambda/src/main.rs:1348` (`load_pool_router()`) and `../inky-lambda/src/main.rs:2260` (`serve_pool()`) and dispatch `INKY_MODE=pool` to a new `run_lambda_pool_runtime()` reusing `Engine::load_with(...)` and `RamCartridgePool` (`../inky-lambda/src/cartridge_pool.rs`).
   - Immediately after `Engine::load_with(...)` uploads GGUF weights into VRAM inside `run_lambda_pool_runtime()`, explicitly call `std::fs::remove_file(&local_path)` and `eng.g.release_backing(false)` (matching `src/lambda.rs:1555-1560`, which `serve_pool()` omits) so `16.28 GiB` is reclaimed from `/tmp` without NVMe writeback stall.
   - Read env vars: `INKY_MODEL_S3`, `INKY_POOL_S3_PREFIX` (`s3://inky-lambda-models-977033859625-us-east-1/cartridges/inkling-research-graph/full_105/`), `INKY_POOL_ROUTER_S3`, `INKY_POOL_ANCHOR_CHUNK` (`core_curated`), `INKY_POOL_RAM_BUDGET_GIB` (`14.0`), `INKY_POOL_TMP_BUDGET_GIB` (`24.0`), `INKY_HOST_PAGED` (`1`), `INKY_SLAB_PAGES` (`256`), `INKY_SPARSE_LEADERS` (`8`), `INKY_MAX_ACTIVE_TOKS` (`500000`), `INKY_TOP_CHUNKS` (`2`).
   - Add a bounded `/tmp/pool/` NVMe LRU chunk resolver using `s5cmd cp` that fetches missing chunks into `/tmp/pool/<chunk>.ikv` (evicting oldest non-anchor `.ikv` files before download so `/tmp` stays within `INKY_POOL_TMP_BUDGET_GIB <= 24 GiB`) **before** calling `RamCartridgePool::mount_chunks_paged()`, bypassing `ensure_ikv_local`'s unbounded `/tmp/ikv_<hash>.ikv` cache (`src/ikv.rs:396-404`).
   - Support `pinned_chunks` and `routing_query` on incoming requests so multi-turn `nanus` runs pin Turn-1 chunks and hit `0 ms` VRAM prefix reuse on Turns 2..N.
2. **Official Inkling 2 Mini `<|content_xml|>` / `<|content_invoke_tool_json|>` Chat & Tool Codec (`../inky-lambda/src/lambda.rs:149,251,403` and `../inky-lambda/src/lanes.rs:135,253`):**
   - Implement exact rendering parity with `https://huggingface.co/thinkingmachines/Inkling-2-Mini/raw/main/chat_template.jinja` and invariant cartridge prefix framing:
     - When cartridges are mounted, keep `header_str` fixed as `<|message_system|><|content_text|>Thinking effort level: <v><|end_message|><|message_system|><|content_text|>` so `vram_header_key` remains invariant across Turns 1..N (`exact_hit = true`), close the mounted `.ikv` corpus block with `<|end_message|>` at the start of the per-turn suffix, then emit `<|message_system|>tool_declare<|content_xml|>[...]<|end_message|>` (key-sorted compact JSON tool specs: `description`, `name`, `parameters`, `type`) when `tools` is non-empty, followed by rendered multi-turn `messages[]` without repeating the effort header. (In `monolithic` mode, inspect the `.ikv` `bos_stripped` header and prepend `header_str` only when `bos_stripped > 0`.)
     - Render multi-turn `messages` using `<|message_system|>`, `<|message_user|>`, `<|message_model|>`, and `<|message_tool|>`; resolve `role: "tool"` function names by matching `tool_call_id` against prior assistant `tool_calls[].id`; omit empty `content: ""` on tool-only assistant turns; parse OpenAI `function.arguments` JSON string into a sorted-key object inside `<|message_model|><fn><|content_invoke_tool_json|>{"name":...,"args":{...}}<|end_message|>`; terminate replayed assistant turns with `<|content_model_end_sampling|>`.
   - Extend `StreamSplitter` (`src/lanes.rs:135`) to yield incremental UTF-8 deltas for `<|content_thinking|>` and `<|content_text|>` spans while buffering `<|content_invoke_tool_json|>` spans until `<|end_message|>`, extracting `{"name", "args"}` objects (up to `256` calls per turn), stringifying `args` into OpenAI `function.arguments`, synthesizing deterministic `call_<turn>_<idx>` IDs, and setting `finish_reason = "tool_calls"`.
3. **AWS Lambda Response Streaming SSE Writer & Suffix-Only Token Accounting (`../inky-lambda/src/lambda.rs:311-314,458-475,520,902`):**
   - Add a `LambdaStreamWriter` over localhost `TcpStream` sending `POST /2018-06-01/runtime/invocation/{req_id}/response` with headers `Lambda-Runtime-Function-Response-Mode: streaming`, `Transfer-Encoding: chunked`, `Content-Type: text/event-stream`, and `Trailer: Lambda-Runtime-Function-Error-Type, Lambda-Runtime-Function-Error-Body`.
   - When `request.stream` is `true`, stream HTTP/1.1 chunked `data: <InferenceStreamChunk>\n\n` frames directly from the GPU `on_token` callback (flushing every `<= 4` text/thinking tokens and immediately upon each completed tool call), followed by the terminal `finish_reason`, final `usage` + `pool` telemetry frame, `data: [DONE]\n\n`, and `0\r\n\r\n` (or HTTP chunked error trailers on mid-stream failure).
   - Ensure `usage.prompt_tokens` counts **only conversation suffix tokens** (excluding `.ikv` cartridge tokens), `usage.prefix_tokens` reports mounted `.ikv` tokens separately, and `usage.total_tokens = prompt_tokens + completion_tokens` (fixing both streaming SSE and non-streaming `response_json` at `src/lambda.rs:458-475`).
   - When `request.stream` is `false` or omitted, return inline `InferenceInvocationResponse` JSON on the existing non-streaming response path.
   - Clamp `max_tokens` to `1..=16384` in both `src/lambda.rs:311-314` and `src/main.rs:2384`.
4. **Single-stream Lossless #3 Sparse path for `INKY_MODE=infer` (`../inky-lambda/src/lanes.rs:672-693`):**
   - When `max_lanes == 1` and `sparse.enabled == true` with `ikv_uri` set, dispatch through Lossless #3 Sparse `KvPageWht2` (`88 tok/s`) instead of dense `step_lanes_batch_with_prefix` / `k_attn_lanes` (`21 tok/s`, `src/lanes.rs:686`).
5. **Build and push immutable `x86_64` OCI image + SOCI index to ECR:**
   - Build `../inky-lambda/deploy/Dockerfile.lambda` (`--platform linux/amd64 --provenance=false --sbom=false`), push immutable tag `977033859625.dkr.ecr.us-east-1.amazonaws.com/inky-lambda:v0.2.0-pool-stream-tools`, and attach a Seekable OCI (SOCI) lazy-loading index so Lambda Managed Instances GPU streams container image layers on demand during cold wake.

### Phase 2 — Portal CDK Infrastructure & Limits (`inkytinky/infra/` & `crates/portal-types/`)
6. **Extend `infra/lib/config.ts`, `infra/bin/portal.ts`, and `crates/portal-types/src/limits.rs`:**
   - Keep `PROJECT_ASSESS_MAX_CONCURRENCY = 3` and add `PROJECT_ASSESS_MAX_CONCURRENCY_GPU = 1` in `crates/portal-types/src/limits.rs`; under GPU inference only (`PROJECT_ASSESS_SINGLE_GROUP = "true"` on `project-verifier-lambda`), enforce single constant SQS FIFO `MessageGroupId = "project-assess"` in `crates/portal-aws/src/sqs_projects.rs` with `PROJECT_ASSESS_ESM_MAX_CONCURRENCY_GPU = 2` (AWS Lambda's SQS ESM floor) + `batchSize: 1` in `infra/lib/config.ts:32`, align `PROJECT_ASSESS_MEMORY_MIB = 3_008` in `crates/portal-types/src/limits.rs:198` (matching `PROJECT_ASSESS_LAMBDA_MEMORY_MIB = 3_008` in `infra/lib/config.ts:25`), and raise `PROJECT_ASSESS_LEASE_SECONDS` from `1_200` to `1_800` in `crates/portal-types/src/limits.rs:195,238` (strictly exceeding both `PROJECT_ASSESS_TIMEOUT_SECONDS = 900` and `PROJECT_ASSESS_VISIBILITY_TIMEOUT_SECONDS = 1_080`); update `infra/tests/portal-stack.test.ts`.
   - Allow omitted `nanusBaseUrl` in `parsePortalStackConfig` (`infra/lib/config.ts:141-154` and `infra/tests/portal-stack.test.ts:457-463`) whenever `enableGpuInference` or `sharedInferenceLambdaArn` is set alongside `nanusProvider === 'inkling-2-mini'`.
   - Add optional validated fields: `enableGpuInference` (`boolean`, default `false`), `sharedInferenceLambdaArn` (used by same-account `staging` to target `prod`'s `inky-lambda-gpu-prod:$LATEST.PUBLISHED`), `inferenceStreaming` (`boolean`, default `true`), `inferenceImageUri` (required when `enableGpuInference === true`, parsed into `ecr.IRepository` + `tagOrDigest` for `lambda.DockerImageCode.fromEcr`), `inferenceModelBucketName` (default `inky-lambda-models-977033859625-us-east-1`), `inferenceModelS3Key` (`Inkling-2-Mini-Q4_K_M.gguf`), `inferenceCartridgeMode` (`pool | monolithic | none`, default `pool`), `inferencePoolS3Prefix` (`cartridges/inkling-research-graph/full_105/`), `inferenceMonolithicIkvKey` (`cartridges/inkling-research-graph/monolithic/research_notes_684k.ikv`), `inferenceInstanceTypes` (default `['g6e.xlarge']`), `inferenceAcceleratorGib` (`48` or `24`, default `48`), `inferenceMemoryMib` (default `24_576` for `g6e-pool`, `16_384` for `g6e-mono`, `8_192` for 24 GB), `inferenceMemoryGibPerVcpu` (default `8.0` on `g6e-pool`, `4.0` on `g6e-mono` and 24 GB), `inferenceHostPaged` (`boolean`, default `true`), `inferenceMinEnvs` (`0`), `inferenceMaxEnvs` (`1`), `inferenceMaxVcpu` (`12`).
   - Enforce synth-time invariants: `enableGpuInference` and `sharedInferenceLambdaArn` are mutually exclusive; `enableGpuInference` requires a non-empty `inferenceImageUri`; if `inferenceAcceleratorGib <= 24`, `inferenceHostPaged` must be `true` and `inferenceCartridgeMode` must not be `monolithic`; `inferenceMaxEnvs` is capped at `1`; `inferenceMaxVcpu` is at least `12` (matching `aws-cdk-lib@2.278.0` L2 `lambda.CapacityProvider` validation); if `inferenceMemoryMib > 16_384`, `inferenceMemoryGibPerVcpu` must be `>= 8.0`.
7. **Add `infra/lib/inference-construct.ts` and wire into `infra/lib/portal-stack.ts` (using native `aws-cdk-lib@2.278.0` L2 constructs — zero Custom Resources):**
   - When `enableGpuInference` is true (`prod`): provision dedicated VPC `inkytinky-lmi-gpu-prod` (`10.78.0.0/16`, 2 AZs, `natGateways: 0`, explicit `subnetConfiguration` with `ec2.SubnetType.PRIVATE_ISOLATED` only — zero IGW, zero public IPv4), S3 VPC Gateway Endpoint, dual-stack subnets with an egress-only internet gateway route to `2600:1f70:8000::/39` for CloudWatch Logs (the block is specific to `us-east-1`, so synthesis is rejected unless the stack `env` resolves to that region; an environment-agnostic stack is rejected too), zero-inbound GPU Security Group, `inky-lambda-cp-operator-prod` role (`AWSLambdaManagedEC2ResourceOperator`), and explicit `inky-lambda-gpu-prod` execution `iam.Role` attaching both `AWSLambdaBasicExecutionRole` and `AWSLambdaVPCAccessExecutionRole` (required explicitly because `vpc` is bound on `CapacityProvider`, not `DockerImageFunction`) plus exact-bucket read-only S3 on `inferenceModelBucketName`.
   - Provision the Capacity Provider via native `new lambda.CapacityProvider(...)` (`architectures: [lambda.Architecture.X86_64]`, `instanceTypeFilter: lambda.InstanceTypeFilter.allow(...)`, `maxVCpuCount: config.inferenceMaxVcpu`, `scalingOptions: lambda.ScalingOptions.auto()`, `propagateTags: lambda.PropagateTags.explicit(...)`, and a dedicated CloudWatch `logGroup` + `systemLogLevel`).
   - Provision `inky-lambda-gpu-prod` via native `new lambda.DockerImageFunction(...)` (`role`, `code: lambda.DockerImageCode.fromEcr(repo, { tagOrDigest })`, `acceleratorConfig: { acceleratorMemorySize: lambda.AcceleratorMemorySize.GIB_48 }` or `GIB_24`, `memorySize: config.inferenceMemoryMib`, `ephemeralStorageSize: Size.mebibytes(32_768)`, `timeout: Duration.seconds(900)`) and attach it via `capacityProvider.addFunction(fn, { perExecutionEnvironmentMaxConcurrency: 1, executionEnvironmentMemoryGiBPerVCpu: config.inferenceMemoryGibPerVcpu, publishToLatestPublished: true, latestPublishedScalingConfig: { minExecutionEnvironments: 0, maxExecutionEnvironments: 1 } })`.
   - Export stack outputs `InferenceFunctionArn` (`${fn.functionArn}:$LATEST.PUBLISHED`) and `InferenceCapacityProviderArn`.
8. **Wire `infra/lib/projects-construct.ts`:**
   - When either `enableGpuInference` (`prod`) or `sharedInferenceLambdaArn` (`staging`) is configured, pass `NANUS_INFERENCE_LAMBDA_ARN`, `NANUS_INFERENCE_STREAMING`, and default `NANUS_TIMEOUT_SECONDS = 780` to `ProjectAssessorLambda` (staying within AWS on-demand Lambda's `900 s` hard timeout ceiling), grant `lambda:InvokeFunction` strictly on the resolved `inky-lambda-gpu-prod:$LATEST.PUBLISHED` ARN, and withhold `secretsmanager:GetSecretValue` and `NANUS_LLM_SECRET_ARN`.

### Phase 3 — Strict DTO Parity & Stage-2 Assessor Streaming Loopback Bridge (`crates/portal-types/`, `apps/web/`, `services/project-assessor/`)
9. **Update Rust & Valibot `AssessmentRunSummary` schemas (`crates/portal-types/src/project.rs` & `apps/web/src/lib/schemas.ts`):**
   - Add `InferenceCartridgeMode` and `AssessmentInferenceTelemetry` (with integer `avg_ttft_ms: Option<u64>`, `avg_decode_tok_s_x100: Option<u32>`, `peak_active_vram_mib: Option<u32>` so `#[derive(Eq)]` continues to compile) and optional `#[serde(default, skip_serializing_if = "Option::is_none")] pub inference_telemetry: Option<AssessmentInferenceTelemetry>` on `AssessmentRunSummary` (`crates/portal-types/src/project.rs:531-559`).
   - Add matching `AssessmentInferenceTelemetrySchema` and optional `inference_telemetry` field to `AssessmentRunSummarySchema` (`v.strictObject`) in `apps/web/src/lib/schemas.ts:336-347`.
   - Add JSON Schema compliance tests in `crates/portal-types/tests/schema_compliance.rs` and Valibot parsing tests in `apps/web`.
10. **Add `services/project-assessor/assessor/lambda_proxy.py`:**
    - Implement a threaded `http.server.ThreadingHTTPServer` with `protocol_version = "HTTP/1.1"` bound strictly to `("127.0.0.1", 0)` accepting `POST /v1/chat/completions` (`<= 5.5 MiB`).
    - Explicitly whitelist/project allowed OpenAI request fields from `nanus` into `InferenceInvocationRequest` (dropping unsupported extras like `tool_choice`, `parallel_tool_calls`, `max_completion_tokens`) with `stream: true`, `inky_response_format: "openai_chat"`, `session_id = run_id`, `turn`, and `routing_query` (Turn 1) or `pinned_chunks` (Turns 2..N).
    - Immediately flush `HTTP/1.1 200 OK`, `Content-Type: text/event-stream`, `Transfer-Encoding: chunked` headers and emit `: keepalive\n\n` SSE comment frames every `15 s` while waiting for the first `PayloadChunk` (retrying `TooManyRequestsException` `429` with bounded exponential backoff + jitter up to `120 s` when `staging` and `prod` overlap).
    - Call `boto3.client("lambda", config=Config(read_timeout=840)).invoke_with_response_stream(...)`, frame and flush incoming `PayloadChunk` bytes live over HTTP/1.1 chunked encoding, and passively parse the final SSE `pool` / `usage` chunk to capture `pool.chunks` and integer telemetry (`avg_ttft_ms`, `avg_decode_tok_s_x100`, `peak_active_vram_mib`).
    - When `NANUS_INFERENCE_STREAMING=false`, call `invoke(...)` and synthesize OpenAI SSE `chat.completion.chunk` frames (`reasoning_content`, `content`, `tool_calls`, `finish_reason`, `usage`) + `data: [DONE]\n\n` over the same HTTP/1.1 chunked response.
11. **Wire proxy into `services/project-assessor/assessor/handler.py` and `validate.py`:**
    - Add `inference_lambda_arn: str | None` and `inference_streaming: bool` to `NanusRuntimeConfig`; allow omitted `NANUS_BASE_URL` in `load_nanus_config` (`validate.py:148-156`) when `inference_lambda_arn` is set (updating `tests/test_validate.py:154-156`); default `NANUS_TIMEOUT_SECONDS` to `780` (within `validate.py`'s `<= 840 s` ceiling for `900 s` on-demand Lambda) and `context_budget` to `65536` when unset under GPU inference.
    - Add a deterministic bounded helper `extract_routing_query(repo_dir, slug)` in `handler.py` reading up to `2 KiB` from `README.md`/top-level metadata + repository slug.
    - In `_process_record`, start `LambdaOpenAiProxy` inside a context manager when `inference_lambda_arn` is set, inject `http://127.0.0.1:<port>/v1` into `cfg.base_url` before calling `render_nanus_config_toml()`, skip Secrets Manager lookup, and persist integer `inference_telemetry` on the DynamoDB `ASSESSMENT#<slug>` run record.
12. **Add unit & live smoke tests:**
    - Offline unit tests in `services/project-assessor/tests/` exercising live `InvokeWithResponseStream` SSE passthrough, HTTP/1.1 chunked framing, `: keepalive\n\n` during simulated cold wake, synthetic-SSE buffered fallback, `tool_calls` streaming, `5.5 MiB` body cap, field projection, `429` retry backoff, mid-stream `InvokeComplete` error handling, `extract_routing_query`, and Turn-1 chunk pinning.
    - CDK template tests in `infra/tests/portal-stack.test.ts` verifying `batchSize: 1` + ESM `MaximumConcurrency: 2` under GPU inference and `3` otherwise (`900 s` timeout, `1_080 s` SQS visibility, `NANUS_TIMEOUT_SECONDS = 780`), `PRIVATE_ISOLATED` subnets (zero IGW/NAT/public IP), zero-inbound SG, `ExecutionEnvironmentMemoryGiBPerVCpu`, exact-bucket read-only GPU S3 IAM, withheld `NANUS_LLM_SECRET_ARN` grant, and same-account `staging -> prod` `lambda:InvokeFunction` scoping.
    - Live Phase 1/3 smoke verification on `inky-lambda-gpu-prod:$LATEST.PUBLISHED`: verify (a) `s5cmd` downloads cleanly over the `PRIVATE_ISOLATED` S3 VPC Gateway Endpoint with `AWS_REGION` set, (b) `cuMemHostRegister_v2` succeeds inside the LMI-GPU container cgroup (or switch `g6e-pool` to `INKY_HOST_PAGED=0`), (c) `InvokeWithResponseStream` flushes progressive SSE chunks with tool calling + corpus routing, and (d) one end-to-end project assessment against `https://github.com/antstanley/inky-lambda` succeeds and renders cleanly on `GET /api/v1/projects/antstanley-inky-lambda`.

---

## Merge plan

0. **Prerequisite:** Merge [`2026-12-10-projects_explorer_and_assessment_pipeline.md`](2026-12-10-projects_explorer_and_assessment_pipeline.md) into the canonical portal spec first (creating `.specs/portal/specs/08-project-assessment-pipeline.md`, `AssessmentRunSummary`, and project limits).
1. Apply each `Proposed changes` block above to `.specs/architecture-principles.md`, `.specs/portal/specs/00-overview.md`, `.specs/portal/specs/01-domain-model.md`, `.specs/portal/specs/02-cloud-topology-and-iac.md`, `.specs/portal/specs/06-development.md`, and `.specs/portal/specs/08-project-assessment-pipeline.md`; update each touched page's `**Date:**` to the merge date.
2. Create `.specs/portal/specs/09-lambda-gpu-inference.md` from the proposed page block (with standard canonical header metadata and closing `## Assumptions and open questions` section) and index it in `.specs/portal/README.md` and `.specs/portal/specs/00-overview.md`.
3. Fold the `Type changes` `$defs` into `.specs/portal/specs/canonical-types.schema.json` (updating `AssessmentRunSummary` with optional `inference_telemetry`).
4. Flip this file's `**Status:**` to `Merged`, add `**Merged:** YYYY-MM-DD` to its header, and move it to `.specs/changes/merged/`.
5. Update `.specs/README.md`: remove this file from the pending `## Change specs` table.

---

## Assumptions and open questions

**Assumptions**

- Both `prod` and `staging` portal stacks reside in the same AWS account (`977033859625`, `us-east-1`), so granting `lambda:InvokeFunction` on `staging`'s `project-assessor-lambda` execution role suffices without a cross-account resource policy on `inky-lambda-gpu-prod`.
- The target AWS account (`977033859625`, `us-east-1`) retains `s3://inky-lambda-models-977033859625-us-east-1/` containing `Inkling-2-Mini-Q4_K_M.gguf` (`16.3 GiB`) and pre-compiled cartridges (`cartridges/inkling-research-graph/full_105/` with `router.idx` + `105` `.ikv` chunks, and `monolithic/research_notes_684k.ikv`), and has sufficient G/VT vCPU quota for one 4-vCPU GPU host (`g6e.xlarge`, `g5.xlarge`, or `g6.xlarge`).
- AWS Lambda Managed Instances with GPU (`AWS::Lambda::CapacityProvider`, `AcceleratorConfig`, `CapacityProviderConfig`, `ExecutionEnvironmentMemoryGiBPerVCpu`, `PublishToLatestPublished`, `FunctionScalingConfig`) and `InvokeWithResponseStream` (`<= 200 MiB`) remain available in `us-east-1` and match the `aws-cdk-lib@2.278.0` L2 constructs verified in `infra/node_modules/aws-cdk-lib/aws-lambda/`.
- `nanus` `v0.1.0` continues to accept `http://127.0.0.1:<port>/v1` in `[providers.<name>].base_url` without requiring a credential when `INKLING_2_MINI_API_KEY` is unset (verified in `nanus` PR #26), ignores WHATWG SSE `: keepalive\n\n` comment lines, and consumes live OpenAI SSE `delta.tool_calls` + `delta.reasoning_content` via `StreamAccumulator` (`crates/nanus-adapter-openai/src/wire.rs`).
- Thinking Machines' official `Inkling-2-Mini` `chat_template.jinja` (`<|message_system|>tool_declare<|content_xml|>` + `<|content_invoke_tool_json|>`) matches the weights in `Inkling-2-Mini-Q4_K_M.gguf`.

**Decisions**

- *AWS Lambda Response Streaming (`InvokeWithResponseStream`) directly into `nanus` with zero temporary S3 bucket.* **Stream OpenAI SSE frames live from `inky-lambda-gpu-prod` (`Lambda-Runtime-Function-Response-Mode: streaming`, `Transfer-Encoding: chunked`, `Content-Type: text/event-stream`, error trailers) through `lambda_proxy.py` straight to `nanus` `v0.1.0` with `: keepalive\n\n` heartbeats during cold wake, while keeping inline buffered `lambda:InvokeFunction` (re-encoded to synthetic SSE) available behind `NANUS_INFERENCE_STREAMING=false`.** Eliminates end-of-turn buffering latency and S3 round-trips per turn, keeps `inky-lambda-gpu-prod`'s S3 IAM 100% read-only, raises response limits to `200 MiB`, and requires only a single `lambda:InvokeFunction` permission on `project-assessor-lambda`.
- *Strict 1:1 concurrency clamp across Stage-2 assessor and GPU inference (`PROJECT_ASSESS_MAX_CONCURRENCY_GPU = 1`, `PerExecutionEnvironmentMaxConcurrency = 1`, `MaxExecutionEnvironments = 1`, `g6e.xlarge` primary).* **Clamp `project-assessor-lambda` to a maximum of 1 concurrent execution under GPU inference (in both `infra/lib/config.ts` and `crates/portal-types/src/limits.rs`) and pair it 1:1 with a single scale-to-zero `g6e.xlarge` GPU execution environment provisioned via native `aws-cdk-lib@2.278.0` L2 `lambda.CapacityProvider` (`maxVCpuCount = 12`, zero Custom Resources).** Ensures the inference server handles one `nanus` agent at a time, avoids the `21 tok/s` dense-attention bottleneck on `684K+` cartridges (`LMI_GPU_CARTRIDGE_SHARING.md §3`), beats `g6.2xlarge` / `gr6.4xlarge` on both decode speed (`84.4` vs `42.5 tok/s`) and cost per token (`$6.72` vs `$7.01–$11.04 / 1M`), avoids `g6e.2xlarge`'s unused RAM premium on scale-to-zero, and guarantees Turns `2..N` hit the exact same warm GPU environment (`0 ms` VRAM prefix reuse).
- *Defer Amazon S3 Files (`DirectS3Read`) pending `../inky-lambda` throughput benchmarking.* **Use proven `s5cmd` + S3 VPC Gateway Endpoint (`$0.00/GB`, `$0.00/mo`) + bounded `/tmp/pool/` LRU on Day 1, and benchmark AWS's Amazon S3 Files (`aws-cdk-lib/aws-s3files` + `DirectS3Read.enabled`) separately in `../inky-lambda` later.** Keeps Day-1 cold wake throughput deterministic while preserving an optional follow-up simplification that could eliminate `/tmp/pool/` LRU code if POSIX `DirectS3Read` matches `s5cmd`'s parallel S3 range-GET bandwidth.
- *Stay within AWS on-demand Lambda's `900 s` timeout ceiling (`780 s` `nanus` budget / `1,080 s` SQS visibility / `1,800 s` DynamoDB lease) and attach a SOCI ECR index.* **Keep `project-assessor-lambda` at AWS on-demand Lambda's `900 s` hard timeout (`780 s` `nanus` wall-clock cap leaves `120 s` headroom for shallow clone, validation, and S3/DynamoDB commit), set SQS FIFO visibility timeout to `1,080 s` and DynamoDB lease to `1,800 s`, and attach a SOCI lazy-loading index to the `inky-lambda` ECR image.** Trims container image pull time without architectural churn (leaving Lambda Durable Functions as an optional future v2 workflow upgrade).
- *Single shared `prod` GPU inference function used by both `prod` and `staging`.* **Provision `InferenceConstruct` only in `InklingPortalStack-prod` (`enableGpuInference = true`) inside a `PRIVATE_ISOLATED` VPC with an S3 Gateway Endpoint and configure same-account `staging` via `sharedInferenceLambdaArn`.** Eliminates duplicate GPU VPCs, Capacity Providers, cold wakes, and G/VT vCPU quota pressure.
- *Suffix-only `usage.prompt_tokens` accounting and integer `AssessmentInferenceTelemetry`.* **Report mounted `.ikv` cartridge tokens in `usage.prefix_tokens` separately from `usage.prompt_tokens` / `usage.total_tokens`, and persist aggregate telemetry on `AssessmentRunSummary` using integer units (`avg_ttft_ms`, `avg_decode_tok_s_x100`, `peak_active_vram_mib`).** Prevents false Turn-1 context compaction in `nanus --context-mode managed` (`context_budget = 65536`) and preserves Rust `#[derive(Eq)]` + `#[serde(deny_unknown_fields)]` and Valibot `v.strictObject` parity on `GET /api/v1/projects/{slug}`.
- *Native Inkling 2 Mini `<|content_xml|>` / `<|content_invoke_tool_json|>` translation in `../inky-lambda` with zero `nanus` changes.* **Implement Thinking Machines' official `chat_template.jinja` tool-declaration and tool-invocation codec with an invariant cartridge prefix `header_str` inside `../inky-lambda` so `nanus` `v0.1.0` talks standard OpenAI `tools`/`tool_calls` over loopback HTTP while preserving `0 ms` Turn 2..N `exact_hit`.** Matches the model's exact training distribution (`tml-renderers` / `Inkling2`), avoids brittle prompt-hack tool parsing, and requires no fork or modification to `nanus` `v0.1.0`.
- *Tiered Macro-RAG pool (`full_105` via `router.idx` + `core_curated.ikv` + bounded `/tmp/pool/` NVMe LRU + `--host-paged`) as default cartridge mode, with no automated cartridge refresh pipeline.* **Load existing pre-compiled cartridges from `s3://inky-lambda-models-977033859625-us-east-1/` (`router.idx` + `core_curated.ikv` at init, 0–2 dynamic chunks on demand over `$0.00/GB` S3 VPC Gateway into `24 GiB` `/tmp` + `14 GiB` host RAM LRU) and defer automated `INKY_MODE=pack` repacking.** Covers all `23,811` notes (`16.74M` tokens) in `455 MiB` active VRAM (`84.4 tok/s`, `28/30` Complex-30 parity) immediately without adding packing-pipeline infrastructure or GPU repack spend.

**Open questions**

- *`cuMemHostRegister_v2` page-pinning cap inside AWS LMI-GPU container cgroups?* Because `--host-paged` registers its `14 GiB` (`g6e-pool`) or `4 GiB` (24 GB) host-RAM chunk buffer via `cuMemHostRegister_v2(..., CU_MEMHOSTREGISTER_DEVICEMAP)` (`pin_user_pages`), Phase 1 smoke testing must verify LMI-GPU's container `RLIMIT_MEMLOCK` / cgroup pinning ceiling; if registration fails on `g6e-pool`, set `INKY_HOST_PAGED=0` to run Bulk-DMA with pageable host RAM + `64 MiB` pinned staging ring (`~3.7–4.0 GiB` VRAM on the 48 GiB L40S) with zero infra changes.
- *`s5cmd` endpoint resolution inside `PRIVATE_ISOLATED` subnets?* Verify during Phase 1 smoke testing that static `s5cmd` resolves `s3.us-east-1.amazonaws.com` cleanly via the VPC DNS resolver and S3 VPC Gateway Endpoint when `AWS_REGION=us-east-1` is set and zero Internet Gateway is attached.
- *CloudWatch Logs delivery over IPv6?* AWS does not document whether Managed Instances log delivery uses the dual-stack `logs.us-east-1.api.aws` or the IPv4-only `logs.us-east-1.amazonaws.com`. Verify during Phase 1 smoke testing that `inky-lambda-gpu-prod` function logs arrive; if they do not, the IPv6 route does not help and another log path is needed.
- *(Operational smoke check)* Although AWS officially documents `InvokeWithResponseStream` support on Lambda Managed Instances, Phase 1 smoke verification confirms progressive token flushing on `inky-lambda-gpu-prod:$LATEST.PUBLISHED` (with `NANUS_INFERENCE_STREAMING=false` retained as a zero-infra kill-switch).
