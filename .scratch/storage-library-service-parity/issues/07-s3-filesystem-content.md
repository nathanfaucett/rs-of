# 07: S3-compatible filesystem content

**What to build:** Server or service-hosted filesystem replicas can upload and fetch revision-bound file content through an S3-compatible object service while the filesystem catalog and metadata remain locally authoritative. See the [spec](../spec.md).

**Blocked by:** 06: Filesystem content adapter seam.

**Status:** ready-for-agent

- [ ] A real S3-compatible service stores one revision independently of the logical file path and other revisions.
- [ ] Upload, interrupted upload, fetch, interrupted fetch, retry, and cleanup preserve revision and digest invariants.
- [ ] Digest mismatch rejects publication and leaves existing retained content unchanged.
- [ ] Upload and download size limits and deadlines are enforced before provider data becomes visible metadata.
- [ ] S3 lifecycle, credentials, encryption, and provider-specific features are not exposed through the public filesystem interface.
