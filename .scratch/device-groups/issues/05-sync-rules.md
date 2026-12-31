# 05: Replace Selection with Sync Rules

Status: ready-for-agent

Work status: open

Blocked by: 04

Spec: [One way to handle devices](../spec.md)

## What to build

A new Node gets everything by default. An administrator can limit it to chosen Applications, chosen Users, or both, when adding it or later.

## Acceptance checks

- [ ] Without a rule, a second Node receives every Resource, including one created after it joined.
- [ ] With a rule, it receives only matching Resources. If the rule names Applications and Users, a Resource matches both.
- [ ] Both Nodes check the rule before they send and apply. A changed rule takes effect on live exchanges.
- [ ] Nodes do not accept group changes from a Node that has a rule.
- [ ] The three Selection tables, the `/selections` API, its clients, and its UI are deleted.

## Scope and evidence

Data outside a narrower rule stays on disk until 09. Residency does not change.

## Comments
