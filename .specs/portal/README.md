# Inkling Research Portal Specifications

Start with the repo-wide global specifications in [`.specs/`](../README.md):

- [Architecture Principles](../architecture-principles.md)
- [Development Guidelines](../development-guidelines.md)
- [Design Guidelines](../design-guidelines.md)
- [Global Canonical Types Schema](../canonical-types.schema.json)

## Package specification set

Read in numerical order:

| Page | Topic |
|---|---|
| [00-overview.md](specs/00-overview.md) | Problem, goals, non-goals, two-tier single-CloudFront system shape, scope summary |
| [01-domain-model.md](specs/01-domain-model.md) | Canonical path/key scheme, entities, relationships, indexing and hydration lifecycles, query patterns |
| [02-cloud-topology-and-iac.md](specs/02-cloud-topology-and-iac.md) | Single CloudFront distribution routing, S3 buckets, OAC, Key Group, EventBridge + SQS FIFO, AWS CDK stacks |
| [03-api-service.md](specs/03-api-service.md) | Rust HTTP API Lambda routes, `X-Origin-Verify`, CloudFront RSA-SHA256 custom-policy URL signing, error mapping |
| [04-index-rebuilder.md](specs/04-index-rebuilder.md) | S3 change-driven Rust `okf-search` incremental/full sharded index rebuilder, atomic commit, delayed shard GC |
| [05-web-spa.md](specs/05-web-spa.md) | SvelteKit 3 static SPA, Web Worker `okf-search-wasm` host, Service Worker shard cache, BLAKE3-verified Markdown reader |
| [06-development.md](specs/06-development.md) | Per-package concrete limits, security boundary test matrix, local dev workflow, verification gates |
| [07-design-guide.md](specs/07-design-guide.md) | Dark-mode visual design guide, Nordwand Mono typography, WCAG 2.2 AA tokens, approved `L2a` ASCII hero banner (`assets/`) |
| [canonical-types.schema.json](specs/canonical-types.schema.json) | Authoritative Draft 2020-12 JSON Schema for all portal API, indexer, and Web Worker types |
