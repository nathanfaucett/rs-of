# Svelte Headless [![npm](https://img.shields.io/npm/v/@ofsdk/svelte-headless)](https://www.npmjs.com/package/@ofsdk/svelte-headless) [![Web CI](https://github.com/aicacia/svelte-forms/actions/workflows/web.yml/badge.svg)](https://github.com/aicacia/svelte-headless/actions/workflows/web.yml)

Svelte Headless utils

`prepareOffline` registers the app's service worker when online and checks the
existing registration when offline. Pass the worker URL, registration options,
and an async asset check. The result reports `ready`, `incomplete`,
`update-ready`, `unsupported`, or `failed` with its original cause. The app owns
the worker, its cache policy, and user notices. `isOnline()` reports browser
connectivity, not server reachability.
