# 09: Documentation and glossary updates

Status: ready-for-agent

**What to build:** the stable documents describe the shipped shared-Resource behavior, so the contract and the documentation agree. The product goal moves cross-User Resource shares out of the non-goal list and adds the share step to the north-star workflow. The target architecture's ownership table and the three-check section (identity, Resource access, replica placement) state that Resource access now means "owner or settled member role" and that Storage owns grants. The shared glossary and the Storage glossary gain the new terms: Resource Member, Resource Grant, and member role. The Storage design, API, and security documents replace the "no implicit cross-User shares" statements with the grant rules, including revocation semantics. No status table is hand-maintained, and no document links to scratch or temporary directories.

**Blocked by:** 07 (Application SDK attaches a named SQL database by Resource ID), 08 (Independent-process coverage with a second User actor)

- [ ] The product goal lists cross-User Resource shares as supported for this path and shows the share step in the north-star workflow.
- [ ] The target architecture states the grant ownership, the resolver check, and the unchanged Selection boundary.
- [ ] The shared and Storage glossaries define Resource Member, Resource Grant, and member role, limited to domain definitions.
- [ ] The Storage design, API, and security documents describe grants, role clamping, and learned-denial revocation, with the old "no implicit cross-User shares" statements removed.
- [ ] The SDK named-SQL-sync documentation describes the Resource ID attach option.
- [ ] No hand-maintained status table, and no stable document links to scratch or temporary directories.
