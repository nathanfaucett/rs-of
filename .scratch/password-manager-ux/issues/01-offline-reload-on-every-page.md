# 01: Reload every page offline

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can reload or open any page of the app without a network. Today `/settings`, `/trash`, `/tools/generate`, and `/tools/export` show the browser's network error page.

## Acceptance checks

- [ ] After offline setup, every app route loads offline from a direct visit and from a reload.
- [ ] A missing or damaged asset still gives the existing recovery message. The worker does not mix deployments.
- [ ] The published build with a base path has the same behavior.
- [ ] The offline browser suite covers each top-level route.

## Scope and evidence

The worker serves the shell only for the root and vault routes. Logger already serves it for every navigation. Do not change the update policy.

## Comments
