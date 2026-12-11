---
type: project
title: "<Display Name> — <Concise Role for Inkling 2 Mini>"
description: "<One-to-two sentence technical summary of what the project builds and what hardware/workload it targets.>"
resource: "<https://canonical-repo-url>"
tags:
  - inkling-2-mini
  - "<architecture: cuda | metal | cpu | vulkan | webgpu | rocm | tpu | mlx | other>"
  - "<normalized-technique-id>"
trust:
  level: automated-assessment
  assessed_commit: "<40-char-git-sha>"
  assessor: "nanus (<provider>/<model>)"
lifecycle:
  status: active
  last_assessed: "<YYYY-MM-DD>"
sources:
  - id: repo
    resource: "<https://canonical-repo-url>"
    title: "<owner/repo> repository documentation and source code"
  - id: "<corpus-ref-id>"
    resource: "../<relative-corpus-path.md>"
    title: "<Referenced Inkling corpus note title>"
---

# <Display Name>

<Opening technical paragraph summarizing the project's purpose, execution model, target hardware, and how it fits into the Inkling 2 Mini (`inkling2_loop`) ecosystem.[^repo]>

## Overview & Architecture

- **Target model & workload:** <How the project runs Inkling 2 Mini's 24-physical / 48-executed looped MoE architecture (6 prelude, 12 core x3, 6 coda) and what workload it optimizes for.>
- **Hardware & platform:** <Exact target hardware/backends (e.g., NVIDIA L40S, RTX 3090 Ti, Apple M3 Max / M5 Max unified memory, AWS Lambda Managed GPU) and OS/driver constraints.>
- **Execution pipeline:** <Weight loading, attention path, KV-cache layout, batching/multi-lane concurrency, and memory tiering.>
- **Stack & license:** <Primary languages, shader/kernel toolchain, runtime dependencies, and SPDX license.>

## Techniques, Methods & Corpus Links

Describe every technique, architectural method, and feature implemented in the codebase, linking normalized terms directly back to the Inkling OKF corpus:

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | <Curated label> | <Concrete kernel, format, or module detail from repo> | [<Corpus Title>](../<path.md>) |
| Method | <Curated label> | <Concrete implementation detail from repo> | [<Corpus Title>](../<path.md>) |
| Feature | <Curated label> | <Concrete runtime or deployment detail from repo> | [<Corpus Title>](../<path.md>) |

<Short prose callouts explaining non-obvious engineering trade-offs, operating modes (e.g. fast lossy vs `--exact`), or novel methods found in the codebase.>

## Performance Benchmarks

Capture every benchmark metric reported in the repository README, docs, or benchmark scripts. **Never invent numbers** — state `Not reported in repository` for missing columns.

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Prompt Prefill | <Hardware> | <Quant / context length> | <tok/s or ms> | <Baseline or N/A> |
| Token Decode | <Hardware> | <Quant / batch or lanes> | <tok/s> | <Baseline or N/A> |
| TTFT / Cold Start | <Hardware> | <Warm vs cold / cartridge> | <ms or s> | <Baseline or N/A> |
| Memory / VRAM Footprint | <Hardware> | <Context length / KV quant> | <GiB> | <Baseline or N/A> |

## Correctness & Evaluation

- **Numerical & correctness verification:** <Tolerance gates, reference comparisons, `--exact` lossless modes, KL divergence / cosine similarity thresholds, or automated patch-gating criteria.>
- **Quality & downstream evals:** <Perplexity, GSM-100, needle-in-a-haystack / hidden-text retrieval, sprint bench accuracy, or `Not reported in repository`.>
- **Known trade-offs & limitations:** <Lossy compression caveats, non-determinism, hardware/memory minimums, or cold-start bounds.>

## Repository Structure & Key Components

Summarize the load-bearing directories, kernel files, binaries, and configuration knobs observed in the repository:

- `<path/or/module>` — <Responsibility>
- `<path/or/module>` — <Responsibility>

## Quick Start & Usage

Distill prerequisites, environment flags, and build/run commands from the repository documentation:

```bash
# Example build / serve / benchmark commands from the repository README
```

## Corpus References & Further Reading

- [<Corpus Note Title>](../<relative-path.md>) — <Why this corpus document relates to this project's techniques or architecture.>

[^repo]: Source repository inspected at commit `<short-sha>`: <https://canonical-repo-url>
