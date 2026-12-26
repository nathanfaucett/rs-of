# 02: Native file offline readiness and reconnect

**What to build:** Show whether selected filesystem content is available offline. Reuse the Full Residency path and the existing Storage view. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Show incomplete availability when metadata has arrived without bytes. Show Passthrough's provider dependency and unknown readiness for an unverified remote Device.
- [ ] Materialize current Full content. Interrupt and resume, then take the provider offline and read the bytes from the selected Device.
- [ ] Verify offline add, rename, and delete through reconnect. With work queued, verify that deselection and learned revocation block later unauthorized work.
- [ ] Exercise readiness against the composed backend. Update generated clients if the public response changes.
