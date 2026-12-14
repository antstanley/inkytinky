---
"web": minor
---

Convert the SvelteKit 3 web portal to full server-side rendering (SSR) with client-side hydration served via AWS Lambda Web Functions (`nodejs24.x`) behind CloudFront SigV4 Origin Access Control, emitting dynamic project- and document-specific Open Graph and Twitter metadata on every route (including `/projects/[slug]` and `/doc/[...path]`), full sanitized SSR Markdown prose, hash-locked CSP, honest `404` responses, and zero-downtime immutable asset and revision rollouts.
