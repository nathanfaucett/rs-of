# 09: Copy a username or password from the list

Status: ready-for-agent

Work status: open

Blocked by: 08

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can copy a login's username or password from the vault list without opening the item.

## Acceptance checks

- [ ] Each login has Copy username and Copy password when the value exists.
- [ ] A copy does not reveal the value or open the item.
- [ ] Move to Trash is in the item details, not beside the copy actions. The confirmation button says "Move to Trash".
- [ ] The row works at phone width, in the popup, and by keyboard.
- [ ] The popup keeps its Fill action.

## Scope and evidence

Reuse the copy control from ticket 08.

## Comments
