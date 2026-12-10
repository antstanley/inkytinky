---
type: project
title: "erisinky — From-Scratch Rust & Metal Inference Engine for Inkling 2 Mini"
description: "Custom Rust and hand-fused Apple Metal inference engine for Inkling 2 Mini (26.4B total / 3.4B active looped MoE) with zero-copy GGUF mmap, content-hashed .ikv cartridges, WHT-KV4/K3V2 compression, NVMe F_NOCACHE tiering, and 2,200 tok/s prefill."
resource: "https://github.com/Eriskii/erisinky"
tags:
  - inkling-2-mini
  - metal
  - cpu
  - fused-metal-kernels
  - kv-cartridges
  - sparse-kv-paging
  - kv-quantization
  - weight-quantization
  - mmap-weights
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
    resource: "https://github.com/Eriskii/erisinky"
    title: "Eriskii/erisinky repository"
  - id: ikv
    resource: "../article/inkling-ikv.md"
    title: "Pre-processed KV Cartridges & Sparse Paging (IKV)"
  - id: gguf
    resource: "../web/gguf.md"
    title: "GGUF Weight Quantization & Memory Mapping"
  - id: model-card
    resource: "../web/inkling-model-card.md"
    title: "Inkling 2 Mini Model Card"
---

# erisinky

`Eriskii/erisinky` is a from-scratch **Rust + hand-fused Apple Metal** inference engine purpose-built for Apple Silicon Macs running Thinking Machines Lab's **Inkling 2 Mini** (`inkling2_loop`, 26.4B total / 3.4B active MoE parameters).[^repo] It pioneers the **`.ikv` pre-processed KV cartridge format**, **Walsh-Hadamard rotated KV compression (`WHT-KV4` / `WHT-K3V2`)**, **NVMe `F_NOCACHE` cold-page tiering**, and **per-token WHT-2bit-sketch Top-K sparse paging (`Kv256kPool`)**, enabling 256K to 1M–10M token contexts within a ~1–2 GiB baseline RAM footprint on a single Mac laptop.[^ikv]

## Overview & Architecture

- **Target model & workload:** Runs `inkling2_loop` (24 physical layers executed as **48 layer passes** by looping layers 6–17 three times, producing 48 distinct KV/convolution cache slots) for local high-context coding agents and OpenAI-compatible serving.[^repo]
- **Zero-RoPE global attention:** Inkling 2 Mini's 8 global full-attention layers omit RoPE in favor of a learned query-dependent 16-dim relative-position bias (active within 1,024 tokens), allowing `erisinky` to splice pre-encoded `.ikv` cartridges into live context at arbitrary offsets with **zero re-rotation or recompute**.[^ikv]
- **Hardware & platform:** Apple Silicon Macs (benchmarked on **Apple M5 Pro**) using hand-fused Metal shaders, zero-copy `mmap` GGUF weights, and direct NVMe `F_NOCACHE` cold-page spilling.
- **Ecosystem integration:** Ships an OpenAI-compatible HTTP server plus multi-agent KV sharing primitives (`TokenDance` / `KVCOMM`).

## Techniques, Methods & Corpus Links

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | Custom Fused Metal Kernels | Hand-fused Apple Metal shaders achieving up to 2,200 tok/s prefill and 53–70+ tok/s decode (roughly 2x stock `llama.cpp`). | [erisinky — Rust & Metal Inference Engine](../github/erisinky.md) |
| Technique | Pre-processed KV Cartridges | Offline `.ikv` cartridge format (content-hashed, 4 KiB-aligned) injects workspace files directly into global KV cache with zero RoPE re-rotation, cutting file ingestion TTFT by 4.5x–54x. | [Pre-processed KV Cartridges & Sparse Paging](../article/inkling-ikv.md) |
| Technique | Sparse KV Paging | `Kv256kPool` executes per-token WHT-2bit-sketch Top-K sparse paging to scale single-laptop context from 256K up to 1M–10M tokens. | [Pre-processed KV Cartridges & Sparse Paging](../article/inkling-ikv.md) |
| Technique | Low-Bit KV Quantization | Walsh-Hadamard rotated quantization: `WHT-KV4` (3.88x smaller than FP16) and `WHT-K3V2` (6.10x smaller than FP16). | [KVPress — Low-Bit KV Cache Compression](../web/kvpress.md) |
| Technique | Weight Quantization (GGUF / Q4 / Q8) | Native GGUF quantized weight execution for 26.4B / 3.4B active MoE. | [GGUF Weight Quantization & Memory Mapping](../web/gguf.md) |
| Method | Memory-Mapped Weight Loading | Zero-copy `mmap` GGUF loading directly into unified memory. | [GGUF Weight Quantization & Memory Mapping](../web/gguf.md) |
| Method | Tiered VRAM / RAM / Disk KV Offloading | Tiers cold KV pages out to NVMe SSD using `F_NOCACHE` to keep baseline unified-memory overhead around ~1–2 GiB. | [LMCache — Tiered KV Cache Offloading](../web/lmcache-docs.md) |
| Method | Looped Transformer MoE Routing | Dedicated 48-slot KV and convolution cache scheduling across the 24-physical / 48-executed looped MoE graph. | [Inkling 2 Mini Model Card](../web/inkling-model-card.md) |

## Performance Benchmarks

Reported Apple Silicon benchmarks (including Apple M5 Pro):[^repo]

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Raw Prompt Prefill | Apple Silicon (M5 Pro) | Hand-fused Metal kernels, GGUF | **Up to 2,200 tok/s** | Custom Metal fast path |
| Short-Context Decode | Apple Silicon (M5 Pro) | Base decode / Turbo speculative updates | **53–63 tok/s** (70+ tok/s Turbo) | ~2x standard `llama.cpp` |
| Large-Context File Ingestion TTFT | Apple Silicon | Pre-processed `.ikv` cartridges | **~24.9 s** | ~112.2 s uncached (**4.5x to 54x faster**) |
| KV Compression Ratio | Apple Silicon | `WHT-KV4` / `WHT-K3V2` | **3.88x** / **6.10x** vs FP16 | Keeps 256K–10M contexts in ~1–2 GiB RAM |

## Correctness & Evaluation

- **Zero-RoPE offset invariance:** Verified that `.ikv` global KV cartridges splice cleanly at arbitrary token offsets without re-rotation artifacts due to Inkling 2 Mini's NoPE global layers.[^ikv]
- **Compression & sparse paging fidelity:** Evaluates `WHT-KV4` (3.88x) and `WHT-K3V2` (6.10x) Walsh-Hadamard rotated quantization alongside per-token WHT-2bit-sketch Top-K retrieval across 256K+ context windows.
- **Known trade-offs & limitations:** Aggressive `WHT-K3V2` compression and NVMe `F_NOCACHE` cold-page spilling trade a small retrieval latency cost on cold pages for 1M–10M token capacity within laptop RAM budgets.

## Repository Structure & Key Components

- **Rust inference engine & Metal shader suite:** Custom MSL kernels, zero-copy `mmap` GGUF reader, and 48-slot `inkling2_loop` state manager.
- **`.ikv` cartridge toolchain:** Content-hashed, 4 KiB-aligned offline file-to-KV encoder and splice loader.
- **`Kv256kPool` & NVMe tiering:** `WHT-KV4`/`WHT-K3V2` quantization, WHT-2bit-sketch Top-K sparse paging, and `F_NOCACHE` SSD spill manager.
- **OpenAI-compatible server & `TokenDance`/`KVCOMM`:** Multi-agent shared-KV serving interface.

## Quick Start & Usage

```bash
# Clone and build erisinky on Apple Silicon macOS (requires Rust toolchain + Xcode Metal tools)
git clone https://github.com/Eriskii/erisinky.git
cd erisinky
cargo build --release

# See repository README for pre-encoding .ikv workspace cartridges and launching
# the OpenAI-compatible inference server.
```

## Corpus References & Further Reading

- [Pre-processed KV Cartridges & Sparse Paging (IKV)](../article/inkling-ikv.md) — Detailed technical write-up of `.ikv` cartridges and Walsh-Hadamard sparse paging.
- [GGUF Weight Quantization & Memory Mapping](../web/gguf.md) — Zero-copy GGUF format used by `erisinky`.
- [Inkling 2 Mini Model Card](../web/inkling-model-card.md) — Looped 48-pass architecture and zero-RoPE global attention.
- [LMCache — Tiered KV Cache Offloading](../web/lmcache-docs.md) — Related KV cache tiering and disk offloading architectures.

[^repo]: Source repository: https://github.com/Eriskii/erisinky
[^ikv]: [Pre-processed KV Cartridges & Sparse Paging (IKV)](../article/inkling-ikv.md)
