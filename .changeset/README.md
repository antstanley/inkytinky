# Changesets

This repository uses [Changesets](https://github.com/changesets/changesets) to manage versioned GitHub Releases and production deployments.

- Merging to `main` automatically deploys **staging** (`InklingPortalStack-staging` in `us-east-1`).
- Adding a changeset (`pnpm changeset`) queues or updates the automated **Version Packages** release PR.
- Merging the **Version Packages** PR tags `web@<version>`, publishes a **GitHub Release** with changelog notes, and deploys **production** (`InklingPortalStack-prod` in `us-east-1`).
- `web` represents the versioned Inkling Research Portal release (covering Rust Lambdas, SvelteKit 3 SPA, and AWS CDK infrastructure).
