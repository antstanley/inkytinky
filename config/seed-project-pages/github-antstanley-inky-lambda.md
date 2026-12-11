---
type: project
title: "inky-lambda — Hand-Fused Rust + CUDA Serverless GPU Engine for Inkling 2 Mini"
description: "Hand-fused Rust and CUDA inference engine for Inkling 2 Mini targeting AWS Lambda Managed GPU and EC2 spot instances with pre-computed KV cartridges (123 ms TTFT), 4-bit sparse KV attention up to 476k tokens, and shared multi-tenant VRAM."
resource: "https://github.com/antstanley/inky-lambda"
tags:
  - inkling-2-mini
  - cuda
  - fused-cuda-kernels
  - kv-cartridges
  - sparse-kv-paging
  - kv-quantization
  - hybrid-swa-nope
  - serverless-cold-start
  - multi-lane-parallelism
  - looped-moe-routing
trust:
  level: curated-seed
  assessor: "inkytinky template v1"
lifecycle:
  status: active
  last_assessed: "2026-12-10"
sources:
  - id: repo
    resource: "https://github.com/antstanley/inky-lambda"
    title: "antstanley/inky-lambda repository (GPL-3.0+)"
  - id: ikv
    resource: "../article/inkling-ikv.md"
    title: "Pre-processed KV Cartridges & Sparse Paging (IKV)"
  - id: nvidia-matmul
    resource: "../web/nvidia-matmul.md"
    title: "Hand-Fused CUDA GEMM & Matmul Kernels"
  - id: ec2-p4
    resource: "../web/aws-ec2-p4.md"
    title: "Serverless & Spot GPU Deployment Targets"
---

# inky-lambda

`inky-lambda` is a hand-fused **Rust + CUDA** inference engine (GPL-3.0-or-later) built specifically to run **Inkling 2 Mini** on cloud GPU infrastructure — targeting **AWS Lambda Managed GPU instances** and **EC2 spot GPUs**.[^repo] Originally ported from custom Metal implementations, it eliminates heavy Python/PyTorch frameworks in favor of a low-overhead native Rust + CUDA runtime with pre-computed **KV cartridges**, **128-token block sparse attention**, **4-bit KV cache compression**, and multi-tenant shared VRAM context serving.

## Overview & Architecture

- **Target model & workload:** Serverless and high-concurrency context-heavy queries against Inkling 2 Mini (e.g., querying entire codebases or large document archives up to **476,000 tokens** on a single GPU).[^repo]
- **Hardware & platform:** NVIDIA datacenter GPUs (evaluated on **NVIDIA L40S** / AWS Lambda Managed GPU and EC2 spot GPU instances).
- **Execution pipeline:** Pre-processes static codebases or corpora into reusable **KV cartridges** split into **128-token indexed blocks**; at query time, sparse attention fetches full precision for relevant target pages while keeping non-essential pages compressed in 4-bit KV storage (`~4.25 GiB` VRAM for `~476k` tokens).[^ikv]
- **Memory & DMA hardening:** Uses direct-DMA host-to-device uploads that avoid temporary full-size layout VRAM allocations, and shares a single pre-loaded VRAM context copy across concurrent AWS Lambda invocations.

## Techniques, Methods & Corpus Links

| Category | Technique / Method | Implementation in Repository | Corpus Reference |
|---|---|---|---|
| Technique | Hand-Fused CUDA Kernels | Custom Rust-orchestrated CUDA kernels replacing generic ML frameworks to minimize launch overhead and HBM traffic. | [Hand-Fused CUDA GEMM & Matmul Kernels](../web/nvidia-matmul.md) |
| Technique | Pre-processed KV Cartridges | Pre-computes static repository/document contexts into reusable cartridges that load directly into GPU memory, cutting codebase TTFT from 10.7 s to 123 ms. | [Pre-processed KV Cartridges & Sparse Paging](../article/inkling-ikv.md) |
| Technique | Sparse KV Paging | Splits contexts into 128-token indexed blocks and reads only relevant pages at full fidelity while keeping cold pages compressed. | [Pre-processed KV Cartridges & Sparse Paging](../article/inkling-ikv.md) |
| Technique | Low-Bit KV Quantization | 4-bit KV cache compression fits ~476,000 tokens of live context into ~4.25 GiB of GPU VRAM. | [KVPress — Low-Bit KV Cache Compression](../web/kvpress.md) |
| Technique | Hybrid SWA + Global-NoPE Attention | Exploits Inkling 2 Mini's position-independent Global-NoPE layers so pre-encoded cartridges compose cleanly at arbitrary offsets. | [Inkling 2 Mini Model Card](../web/inkling-model-card.md) |
| Feature | Serverless / Spot GPU Cold-Start Optimization | Engineered for AWS Lambda Managed GPU and EC2 spot lifecycles with shared multi-tenant VRAM contexts and direct-DMA uploads. | [Serverless & Spot GPU Deployment Targets](../web/aws-ec2-p4.md) |
| Feature | Multi-Lane Parallel Agent Inference | Serves concurrent queries against a shared pre-loaded VRAM context without duplicating KV memory. | [vLLM Continuous Batching & Multi-Lane Parallelism](../web/vllm.md) |

## Performance Benchmarks

Measurements reported on **NVIDIA L40S** / AWS Lambda Managed GPU:[^repo]

| Workload / Metric | Hardware Testbed | Configuration / Precision | Measured Result | Baseline / Speedup |
|---|---|---|---|---|
| Codebase Query TTFT | NVIDIA L40S | Pre-computed KV cartridge | **123 ms** | 10.7 s uncached (**~87x faster**) |
| Standard Prompt TTFT | NVIDIA L40S | 2,400-token prompt | **699 ms** | 1,446 ms baseline (**~2.1x faster**) |
| 8x Concurrent Short Queries | NVIDIA L40S | Shared multi-tenant VRAM context | **5.60 s total** | 10.23 s baseline (**~1.83x faster**) |
| Long-Context VRAM Footprint | Single GPU (L40S) | 4-bit KV compression, **476,000 tokens** | **~4.25 GiB VRAM** | Fits massive contexts on single GPU |
| AWS Lambda GPU Cold Start | AWS Lambda Managed GPU | Heavy GPU container initialization | **~72 s** | Improved from ~94 s unoptimized |

## Correctness & Evaluation

- **Long-context needle / hidden-text retrieval:** Validated across **476,000-token** contexts on a single GPU, maintaining high hidden-text retrieval accuracy under 4-bit KV compression and 128-token sparse block indexing.[^repo]
- **Memory safety & DMA correctness:** Eliminates transient VRAM spikes during pageable host-to-device uploads so multi-tenant Lambda invocations do not OOM under concurrency.
- **Known trade-offs & limitations:** Full GPU container cold starts on AWS Lambda Managed GPU remain ~72 s, making warm provisioned or pooled spot instances preferable for latency-sensitive interactive workloads while cartridges deliver sub-150 ms warm TTFT.

## Repository Structure & Key Components

- **Rust + CUDA inference core:** Hand-fused CUDA kernels, Inkling 2 Mini looped MoE execution loop, and zero-framework Rust driver.
- **Cartridge pre-processor & block index:** 128-token chunking, 4-bit KV serialization, and sparse page index builder.
- **Lambda / cloud GPU runtime harness:** Multi-tenant request server sharing pre-loaded VRAM contexts across concurrent invocations.

## Quick Start & Usage

```bash
# Clone and build the Rust + CUDA inference engine (requires CUDA toolkit + Rust toolchain)
git clone https://github.com/antstanley/inky-lambda.git
cd inky-lambda
cargo build --release

# Refer to repository README for pre-encoding KV cartridges and deploying to
# AWS Lambda Managed GPU or EC2 spot instances.
```

## Corpus References & Further Reading

- [Pre-processed KV Cartridges & Sparse Paging (IKV)](../article/inkling-ikv.md) — Core cartridge and sparse paging design realized in CUDA by `inky-lambda`.
- [Hand-Fused CUDA GEMM & Matmul Kernels](../web/nvidia-matmul.md) — Low-level CUDA kernel fusion fundamentals.
- [Serverless & Spot GPU Deployment Targets](../web/aws-ec2-p4.md) — Cloud GPU pricing and cold-start trade-offs.
- [Inkling 2 Mini Model Card](../web/inkling-model-card.md) — Architecture details for looped MoE and Global-NoPE attention.

[^repo]: Source repository (GPL-3.0-or-later): https://github.com/antstanley/inky-lambda
[^ikv]: [Pre-processed KV Cartridges & Sparse Paging (IKV)](../article/inkling-ikv.md)
