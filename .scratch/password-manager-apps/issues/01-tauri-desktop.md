# 01. Run the existing app on desktop

Status: ready-for-agent

Blocked by: None

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on Linux, macOS, and Windows and use it offline.

## Scope

Add one Tauri project under Password Manager. Bundle the static SvelteKit build. Document development and install commands. Update the app scope guidance to allow Tauri packaging. Keep web and extension builds working. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on Linux, macOS, and Windows. Run the existing web and extension build and browser checks.

## Current evidence

The app already uses adapter-static and an index.html fallback. Desktop WebView storage and sync are unverified.
