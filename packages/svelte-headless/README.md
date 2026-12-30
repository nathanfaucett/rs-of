# Svelte Headless [![npm](https://img.shields.io/npm/v/@ofsdk/svelte-headless)](https://www.npmjs.com/package/@ofsdk/svelte-headless) [![Web CI](https://github.com/aicacia/svelte-forms/actions/workflows/web.yml/badge.svg)](https://github.com/aicacia/svelte-headless/actions/workflows/web.yml)

Svelte Headless utils

`prepareOffline` registers the app's service worker when online and checks the
existing registration when offline. Pass the worker URL, registration options,
and optionally an async asset check. The default sends `offline-status` and
expects `{ complete: true }` from the active worker. The result reports
`ready`, `incomplete`, `update-ready`, `unsupported`, or `failed` with its cause.

Call `useOfflineNotices` during component setup to show readiness and network
changes through `createNotifications()`. The app supplies its base path,
storage label and update instructions. Set `checkWorker: false` for extension
pages. Apps own their worker and cache policy. `isOnline()` reports browser
connectivity, not server reachability.
