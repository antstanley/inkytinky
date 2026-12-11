---
type: project
title: "inkling-llama-hive — Loop-Aware Quantization, RWHT128 & Multi-Agent llama.cpp Engine"
description: "High-throughput llama.cpp inference and clean-room quantization system for Inkling 2 Mini featuring loop-aware bit allocation, RWHT128 weight/KV rotation, DFlash2 speculative decoding, and VRAM/RAM offloading for 8–24 GB consumer GPUs."
resource: "https://github.com/godspede/inkling-llama-hive"
tags:
  - inkling-2-mini
  - cuda
  - cpu
  - hybrid-swa-nope
  - weight-quantization
  - kv-quantization
  - prefix-caching
  - llama-cpp-backend
  - kv-tiering-offload
  - looped-moe-routing
trust:
  level: curated-seed
  assessor: "inkytinky template v1"
lifecycle:
  status: active
  last_assessed: "2026-12-10"
sources:
  - id: repo
    resource: "https://github.com/godspede/inkling-llama-hive"
    title: "godspede/inkling-llama-hive repository"
  - id: model-card
    resource: "../web/inkling-model-card.md"
    title: "Inkling 2 Mini Model Card"
  - id: llama-cpp
    resource: "../web/llama-cpp.md"
    title: "llama.cpp & ggml Runtime"
  - id: lmcache
    resource: "../web/lmcache-docs.md"
    title: "LMCache — Tiered KV Cache Offloading"
---

# inkling-llama-hive

`inkling-llama-hive` (paired with the `Inkling-2-Mini-Hive-GGUF` quantization suite by `godspede`) is a specialized C++/CUDA and Python inference, quantization, and multi-agent KV-cache system built over **`llama.cpp`** for **Inkling 2 Mini**.[^repo] It specifically targets consumer NVIDIA GPUs (**8 GB to 24 GB VRAM tiers**) and CPU offloading, combining loop-aware GGUF quantization, **128-wide Rademacher Walsh-Hadamard Transform (`RWHT128`)** weight and live KV rotation, and **DFlash2** speculative decoding.

## Overview & Architecture

- **Target model & workload:** Exploits Inkling 2 Mini's 24-physical-layer looped topology — **6 Prelude layers ($L_0$–$L_5$)**, **12 Core layers ($L_6$–$L_{17}$) looped 3x per token**, and **6 Coda layers ($L_{18}$–$L_{23}$)** — alongside its hybrid sliding-window attention (SWA) and Global-NoPE layers.[^model-card]
- **Hardware & platform:** Consumer NVIDIA CUDA GPUs (8 GB to 24 GB VRAM, benchmarked on **RTX 3090 Ti**) plus CPU/system-RAM tiering via `llama.cpp` / `ggml`.
- **Execution pipeline:** Runs as a drop-in `llama-server` extension toggled via `INKLING_RWHT128_WEIGHTS`, `INKLING_LIVE_WHT_RADEMACHER`, and `INKLING_LIVE_WHT_KV=global`, supporting quantized KV caches (`-ctk q4_0 -ctv q4_0`) and companion drafter speculative decoding (`--spec-draft-n-ubatch 16`).
- **Multi-agent KV management:** Minimizes long-range context footprints via hybrid SWA + Global-NoPE KV handling and VRAM/RAM offloading to sustain parallel agent lanes on single consumer GPUs.

## Techniques, Methods & Corpus Links

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | Hybrid SWA + Global-NoPE Attention | Applies live WHT rotation (`INKLING_LIVE_WHT_KV=global`) specifically to Global-NoPE KV caches while exploiting SWA locality to shrink memory. | [Inkling 2 Mini Model Card](../web/inkling-model-card.md) |
| Technique | Weight Quantization (GGUF / Q4 / Q8) | Loop-aware bit allocation assigns higher precision (`Q6_K` / `Q5_1`) to the 3x-looped Core layers while keeping outer single-pass layers tighter, paired with offline `RWHT128` weight rotation. | [GGUF Weight Quantization & Memory Mapping](../web/gguf.md) |
| Technique | Low-Bit KV Quantization | Combines `q4_0` K/V cache quantization (`-ctk q4_0 -ctv q4_0`) with live Rademacher WHT activation/KV rotation to preserve accuracy under 4-bit KV. | [KVPress — Low-Bit KV Cache Compression](../web/kvpress.md) |
| Technique | Prefix & Shared Context Caching | Reuses shared context state across parallel agent requests in the multi-agent hive server. | [vLLM Automatic Prefix Caching](../web/vllm-prefix-caching.md) |
| Method | Tiered VRAM / RAM / Disk KV Offloading | Balances VRAM and host system RAM tiers for 8 GB–24 GB consumer GPUs. | [LMCache — Tiered KV Cache Offloading](../web/lmcache-docs.md) |
| Method | Looped Transformer MoE Routing | Explicitly models error compounding across the 3x Core loop ($L_6$–$L_{17}$) when selecting per-tensor quantization recipes and companion drafters (`DFlash2`). | [Inkling 2 Mini Model Card](../web/inkling-model-card.md) |
| Feature | llama.cpp Runtime Integration | Drop-in `llama-server` flags and unrotated stock-compatible GGUF variants. | [llama.cpp & ggml Runtime](../web/llama-cpp.md) |

## Performance Benchmarks

Reported benchmarks on consumer CUDA hardware:[^repo]

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Token Decode (Speculative) | NVIDIA RTX 3090 Ti (24 GB) | `LoopQ6K-DownQ51-Core-RWHT128` + `DFlash2` (`Q4K`/`Q8`) drafter + `q4_0` KV | **~169 tok/s** | Accelerated via DFlash2 speculative decoding |
| Model VRAM Footprint | NVIDIA RTX 3090 Ti (24 GB) | Loop-aware `LoopQ6K-DownQ51-Core-RWHT128` | **17.74 GiB** | Uniform `All24-Q5K` (17.84 GiB) |
| Prompt Prefill | Consumer GPU (8–24 GB) | `llama-server` CUDA | Not reported in repository | N/A |

## Correctness & Evaluation

- **KL divergence reduction:** Offline `RWHT128` weight rotation paired with live activation rotation (`imatrix-rwht128`) cuts Kullback-Leibler (KL) divergence by **~64.9%** relative to standard shipped `IQ4_NL` baselines.[^repo]
- **Task accuracy (GSM-100):** Loop-aware quantization reaches **96 / 100 on GSM-100**, outperforming uniform `All24-Q5K` quantization while using less VRAM (`17.74 GiB` vs `17.84 GiB`).[^repo]
- **Known trade-offs & limitations:** Rotated `RWHT128` GGUF weights require the `INKLING_RWHT128_WEIGHTS=1` patched `llama.cpp` runtime; unrotated `LoopQ6K-DownQ51-Core.gguf` variants remain compatible with stock `llama.cpp` at slightly higher KL divergence.

## Repository Structure & Key Components

- **`llama.cpp` runtime patches & env controls:** Implements `RWHT128` weight rotation, live Rademacher WHT activation/KV rotation, and Inkling 2 Mini looped layer execution.
- **Quantization & imatrix recipes:** Clean-room loop-aware bit allocation profiles (`LoopQ6K-DownQ51-Core`) and `DFlash2` companion drafter recipes (`Mix-Q4K-SelQ8`).
- **Multi-agent hive orchestration:** Server configuration and KV-cache offloading glue targeting 8–24 GB consumer GPUs.

## Quick Start & Usage

```bash
# Run Inkling 2 Mini with RWHT128 rotation, 4-bit KV cache, and DFlash2 speculative decoding
INKLING_RWHT128_WEIGHTS=1 \
INKLING_LIVE_WHT_RADEMACHER=1 \
INKLING_LIVE_WHT_KV=global \
./llama-server \
  -m Inkling-2-Mini-LoopQ6K-DownQ51-Core-RWHT128.gguf \
  -md Inkling-2-Mini-DFlash2-Mix-Q4K-SelQ8.gguf \
  --spec-draft-n-ubatch 16 \
  -ctk q4_0 -ctv q4_0 -ngl 999
```

*(Omit `INKLING_RWHT128_WEIGHTS=1` when loading unrotated `LoopQ6K-DownQ51-Core.gguf` on stock `llama.cpp`.)*

## Corpus References & Further Reading

- [Inkling 2 Mini Model Card](../web/inkling-model-card.md) — Looped 6+12x3+6 architecture and Global-NoPE attention structure.
- [llama.cpp & ggml Runtime](../web/llama-cpp.md) — Upstream C++/CUDA runtime extended by `inkling-llama-hive`.
- [LMCache — Tiered KV Cache Offloading](../web/lmcache-docs.md) — Related multi-tier VRAM/RAM KV offloading techniques.
- [vLLM Automatic Prefix Caching](../web/vllm-prefix-caching.md) — Prefix sharing patterns for multi-agent workloads.

[^repo]: Source repository and companion Hive GGUF documentation: https://github.com/godspede/inkling-llama-hive
[^model-card]: [Inkling 2 Mini Model Card](../web/inkling-model-card.md)
