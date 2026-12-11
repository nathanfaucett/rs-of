# Direct peer owner composition tests

This suite stays at the repository root because no single package owns the workflows. It runs the public KV and File System wrappers over the SDK's approved peer transport with the real signaling process. KV checks offline updates and tombstones across reload and repeat exchange. File System checks metadata exchange, denied content fetch, and a separate successful fetch. The [SDK browser suite](../../packages/sdk/direct-peer-transport.md#browser-tests) checks the transport itself.

With Chromium, the built SDK and signaling client, the KV and File System WASM builds and wrappers, and the signaling binary available, run from the repository root:

```sh
pnpm exec playwright test -c tests/direct-peer-owners/playwright.config.mjs
```

The default binary is `target/debug/signaling-server`. Set `SIGNALING_SERVER_BIN` to use another binary. These loopback tests do not qualify WAN or signed-in Storage workflows.
