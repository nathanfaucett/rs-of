# 18: Make sharing clear for the owner

Status: ready-for-agent

Work status: open

Blocked by: 16

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

An owner can invite a person with the sharing ID that the person copied from Settings, correct a failed invite, and confirm before a revoke.

## Acceptance checks

- [ ] A signed-in User can see and copy their own sharing ID.
- [ ] The invite form says where to get the other person's ID.
- [ ] A failed invite keeps the input and shows the error at the field.
- [ ] Revoke asks for confirmation. It says that the member keeps the copy they already have.
- [ ] A real-Node sharing test covers invite failure, success, and revoke.

## Scope and evidence

The account subject is the sharing ID. No contract change is needed. Email invites are out of scope.

## Comments
