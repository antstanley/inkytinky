---
type: project
title: "inky — 24-Lane Apple M5 Unified Memory Engine for Background Coding Agents"
description: "High-throughput, parallelized local Rust and Metal 4 inference engine tuned for Apple M5 Max Macs (128 GB+ unified memory) running 24 concurrent Inkling 2 Mini agent lanes at 267.2 verified cards/hour."
resource: "https://github.com/robotgamedevelopers/inky"
tags:
  - inkling-2-mini
  - metal
  - fused-metal-kernels
  - prefix-caching
  - kv-quantization
  - multi-lane-parallelism
  - unified-memory-local
  - mmap-weights
  - looped-moe-routing
trust:
  level: curated-seed
  assessor: "inkytinky template v1"
lifecycle:
  status: active
  last_assessed: "2026-12-10"
sources:
  - id: repo
    resource: "https://github.com/robotgamedevelopers/inky"
    title: "robotgamedevelopers/inky repository"
  - id: erisinky
    resource: "../github/erisinky.md"
    title: "erisinky — Rust & Metal Inference Engine"
  - id: model-card
    resource: "../web/inkling-model-card.md"
    title: "Inkling 2 Mini Model Card"
  - id: kvpress
    resource: "../web/kvpress.md"
    title: "KVPress — Low-Bit KV Cache Compression"
---

# inky

`robotgamedevelopers/inky` is a high-throughput, multi-lane local inference engine for **Inkling 2 Mini** engineered specifically for **Apple M5 Macs with large unified memory (128 GB+)**.[^repo] Rather than optimizing single-user interactive chat latency, `inky` is built to saturate Apple M5 GPU neural accelerators and Metal 4 fast paths across **24 concurrent background lanes** powering autonomous coding-agent pipelines (such as *nova sprint*).

## Overview & Architecture

- **Target model & workload:** Bulk, parallelized background coding-agent workloads running native GGUF ship weights (e.g., standard `Q4_K_M` without extra re-quantization or int8 activations) across **24 simultaneous context lanes**.[^repo]
- **Hardware & platform:** **Apple M5 Max MacBook Pro (128 GB unified memory)** exploiting M5 GPU neural accelerators, Metal 4 tensor-core prefill paths, and expanded wired GPU memory (`iogpu.wired_limit_mb=118000`).
- **Two explicit execution modes:**
  - **Default mode (Fast & Lossy):** Compresses keys and values to **4-bit**, retrieves relevant full-attention blocks past 64K tokens of context, reuses shifted K/V spans across lanes, and runs prefill attention on M5 tensor cores without strict determinism guarantees.
  - **`--exact` mode (Lossless & Deterministic):** Retains full **16-bit K/V cache** over every token and executes a deterministic, lossless prefill path for reference verification and debugging.

## Techniques, Methods & Corpus Links

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | Custom Fused Metal Kernels | Metal 4 kernels exploiting Apple M5 GPU neural accelerators and tensor-core prefill paths. | [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) |
| Technique | Low-Bit KV Quantization | Default mode compresses K/V tensors to 4-bit with sparse full-attention block retrieval beyond 64K context; `--exact` preserves 16-bit KV. | [KVPress — Low-Bit KV Cache Compression](../web/kvpress.md) |
| Technique | Prefix & Shared Context Caching | Reuses shifted K/V spans across parallel coding-agent lanes to cut redundant prefill work. | [vLLM Automatic Prefix Caching](../web/vllm-prefix-caching.md) |
| Feature | Multi-Lane Parallel Agent Inference | Schedules 24 concurrent lanes wide for bulk autonomous agent throughput (*nova sprint*). | [vLLM Continuous Batching & Multi-Lane Parallelism](../web/vllm.md) |
| Feature | Apple Silicon Unified Memory Scaling | Configures macOS GPU wired memory (`iogpu.wired_limit_mb=118000`) to dedicate ~118 GB of a 128 GB M5 Max to concurrent KV pools and weights. | [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) |
| Method | Memory-Mapped Weight Loading | Loads standard ship GGUF `Q4_K_M` weights directly into Apple unified memory. | [GGUF Weight Quantization & Memory Mapping](../web/gguf.md) |

## Performance Benchmarks

Reported throughput on the repository's **sprint bench** workload (`inky v3.0.5+`):[^repo]

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Bulk Agent Throughput (Sprint Bench) | Apple M5 Max (128 GB unified) | **24 lanes wide**, native `Q4_K_M` GGUF, default 4-bit KV + M5 tensor-core prefill | **267.2 correct cards/hour** | Measured end-to-end verified agent completions |
| Wired GPU Memory Budget | Apple M5 Max (128 GB unified) | `sysctl iogpu.wired_limit_mb=118000` | **~118 GB wired** | Enables 24 concurrent long-context lanes |
| Single-Stream Decode | Apple M5 Max (128 GB) | Not primary metric (batch-oriented) | Not reported in repository | N/A |

## Correctness & Evaluation

- **End-to-end verified sprint bench:** Performance is reported in **correct cards/hour** (`267.2` on `v3.0.5+`), measuring actual verified task completion quality under 4-bit KV compression and >64K sparse retrieval rather than raw tokens/sec alone.[^repo]
- **Exact reference mode (`--exact`):** Provides a built-in 16-bit lossless, fully deterministic prefill/decode mode to audit numerical divergence against the default fast path.
- **Known trade-offs & limitations:** Requires 128 GB+ Apple Silicon unified memory (specifically tuned for M5 Metal 4 neural accelerators) and elevated macOS `iogpu.wired_limit_mb` sysctl limits; default mode trades determinism for maximum 24-lane throughput.

## Repository Structure & Key Components

- **Metal 4 / M5 shader backend:** Fast-path tensor-core prefill kernels, 4-bit KV compression, and shifted K/V span reuse.
- **24-lane parallel scheduler:** Batch-first engine tailored to background coding-agent queues (*nova sprint*).
- **Exact verification path (`--exact`):** Deterministic 16-bit KV reference execution mode.

## Quick Start & Usage

```bash
# On macOS (128 GB M5 Max), raise GPU wired memory limit before launching 24 lanes:
sudo sysctl iogpu.wired_limit_mb=118000

# Clone and follow repository README for running default (fast) vs --exact (16-bit deterministic) modes:
git clone https://github.com/robotgamedevelopers/inky.git
cd inky
```

## Corpus References & Further Reading

- [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) — Related Apple Silicon Metal inference architecture for Inkling 2 Mini.
- [KVPress — Low-Bit KV Cache Compression](../web/kvpress.md) — 4-bit KV compression trade-offs at >64K context lengths.
- [Inkling 2 Mini Model Card](../web/inkling-model-card.md) — Model architecture enabling shifted K/V reuse on Global-NoPE layers.

[^repo]: Source repository: https://github.com/robotgamedevelopers/inky
