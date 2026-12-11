---
type: project
title: "inkling-2-mini-metal-kernel-tuning — Correctness-Gated Apple Metal Kernels"
description: "Automated, correctness-gated Metal shader optimization suite accelerating Inkling 2 Mini prefill and decode on Apple Silicon (M3 Max 64 GB, Strata v0.2.21)."
resource: "https://github.com/chrispatil/inkling-2-mini-metal-kernel-tuning"
tags:
  - inkling-2-mini
  - metal
  - fused-metal-kernels
  - flash-attention
  - correctness-gated-tuning
  - looped-moe-routing
trust:
  level: curated-seed
  assessor: "inkytinky template v1"
lifecycle:
  status: active
  last_assessed: "2026-12-10"
sources:
  - id: repo
    resource: "https://github.com/chrispatil/inkling-2-mini-metal-kernel-tuning"
    title: "chrispatil/inkling-2-mini-metal-kernel-tuning repository"
  - id: model-card
    resource: "../web/inkling-model-card.md"
    title: "Inkling 2 Mini Model Card"
  - id: erisinky
    resource: "../github/erisinky.md"
    title: "erisinky — Rust & Metal Inference Engine"
  - id: triton
    resource: "../web/triton.md"
    title: "Triton & Correctness-Gated Kernel Tuning"
---

# inkling-2-mini-metal-kernel-tuning

`inkling-2-mini-metal-kernel-tuning` documents an automated, correctness-gated Apple Metal kernel optimization campaign for running Thinking Machines Lab's **Inkling 2 Mini** looped Mixture-of-Experts (MoE) model on Apple Silicon (targeting the **Strata v0.2.21** runtime on an **M3 Max 64 GB**).[^repo] Rather than relying on ad-hoc hand edits, AI agents iteratively propose Metal shader patches that are only retained when they clear a strict numerical correctness gate and deliver measurable speedup on real Inkling 2 Mini workloads.

## Overview & Architecture

- **Target model & workload:** Optimizes prefill and single-stream token decode for Inkling 2 Mini's looped transformer MoE execution graph (where core layers execute repeatedly per token).[^model-card]
- **Hardware & platform:** Apple Silicon unified memory GPUs — benchmarked on an **Apple M3 Max (64 GB)** running macOS Metal shaders.
- **Execution pipeline:** Extends the **Strata v0.2.21** Metal backend via modular, independently benchmarked shader patches targeting decode-bound GEMV/MoE dispatch and prefill attention bottlenecks.
- **Optimization workflow:** Generates candidate Metal patches via automated agents, validates every patch against numerical reference outputs, and merges only correctness-verified speedups (36–39 retained patches out of 122 candidates).

## Techniques, Methods & Corpus Links

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | Custom Fused Metal Kernels | Hand- and agent-tuned Metal Shading Language (MSL) shaders fusing decode and MoE operations to cut Apple Silicon memory-bandwidth traffic. | [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) |
| Technique | Memory-Efficient / Flash Attention | Tiled Metal attention improvements targeting prompt-processing (prefill) throughput on Apple GPU threadgroups. | [Memory-Efficient & Flash Attention](../web/xformers.md) |
| Method | Correctness-Gated Kernel Tuning | Every candidate shader patch must pass automated numerical verification against the unpatched Strata reference before acceptance (36–39 / 122 patches accepted). | [Triton & Correctness-Gated Kernel Tuning](../web/triton.md) |
| Method | Looped Transformer MoE Routing | Targets hot-path kernels executed across Inkling 2 Mini's repeated core MoE passes where per-kernel savings compound 3x per token. | [Inkling 2 Mini Model Card](../web/inkling-model-card.md) |
| Feature | Apple Silicon Unified Memory Scaling | Tuned specifically for Apple Silicon M3 Max 64 GB unified memory bandwidth characteristics. | [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) |

## Performance Benchmarks

Reported measurements from the repository's M3 Max 64 GB benchmark suite against unpatched Strata v0.2.21:[^repo]

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Token Decode | Apple M3 Max (64 GB) | Strata v0.2.21 + retained Metal patches | **55.4 tok/s** | ~40.8 tok/s (**+35% to +36%**) |
| Prompt Processing (Prefill) | Apple M3 Max (64 GB) | Strata v0.2.21 + retained Metal patches | **+15% faster** | Baseline Strata v0.2.21 |
| End-to-End Pipeline Throughput | Apple M3 Max (64 GB) | Full decode + prefill benchmark | **+33% overall** | Baseline Strata v0.2.21 |
| Memory / VRAM Footprint | Apple M3 Max (64 GB) | Unified memory | Not reported in repository | N/A |

## Correctness & Evaluation

- **Automated correctness gate:** All 122 generated Metal kernel candidates were executed through a strict automated numerical validation harness comparing outputs against the reference Strata v0.2.21 kernels; patches failing numerical tolerances or regressing speed were automatically discarded, yielding **36–39 retained verified patches**.[^repo]
- **Downstream task evals:** Focused on kernel-level numerical equivalence and end-to-end throughput rather than standalone NLP task benchmarks (downstream task scores: `Not reported in repository`).
- **Known trade-offs & limitations:** Optimizations are calibrated against Apple M3 Max threadgroup/register geometry and Strata v0.2.21 internals; gains on M4/M5 or non-Strata Metal runtimes require re-benchmarking.

## Repository Structure & Key Components

- **Metal kernel patch series:** Incremental, self-contained MSL shader patches targeting Inkling 2 Mini hot spots on Strata v0.2.21.
- **Correctness & benchmark harness:** Automated validation scripts gating every patch on numerical equivalence plus decode/prefill latency measurements.
- **Experiment logs & reports:** Documentation tracking candidate patches, rejection causes, and cumulative speedup across the 122-patch search.

## Quick Start & Usage

```bash
# Clone the tuning repository and inspect retained Metal patches for Strata v0.2.21
git clone https://github.com/chrispatil/inkling-2-mini-metal-kernel-tuning.git
cd inkling-2-mini-metal-kernel-tuning

# Review README.md for applying the patch set against a local Strata v0.2.21 checkout
# and running the Apple Silicon correctness + decode/prefill benchmark suite.
```

## Corpus References & Further Reading

- [Inkling 2 Mini Model Card](../web/inkling-model-card.md) — Explains the looped MoE architecture whose 3x core passes magnify per-kernel Metal speedups.
- [Triton & Correctness-Gated Kernel Tuning](../web/triton.md) — Background on automated, tolerance-gated GPU kernel tuning workflows.
- [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) — Companion Apple Silicon Metal architecture benchmarks for Inkling 2 Mini.

[^repo]: Source repository: https://github.com/chrispatil/inkling-2-mini-metal-kernel-tuning
[^model-card]: [Inkling 2 Mini Model Card](../web/inkling-model-card.md)
