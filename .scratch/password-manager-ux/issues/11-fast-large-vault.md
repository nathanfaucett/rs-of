# 11: Keep a large vault fast

Status: ready-for-agent

Work status: open

Blocked by: 09

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User with 1,000 items can scroll, search, and clear a search without a visible delay.

## Acceptance checks

- [ ] The list renders only the rows near the view.
- [ ] With 1,000 items, each search change and clear updates in less than 100 ms on the measured machine. Record the machine and result.
- [ ] Keyboard use, focus return, and the announced item count still work.
- [ ] Row heights still fit long names and phone width.

## Scope and evidence

Clearing a search took 0.8 seconds with 1,000 items. Reuse an existing virtual list library.

## Comments
