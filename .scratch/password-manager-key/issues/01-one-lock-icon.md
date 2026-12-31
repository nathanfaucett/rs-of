# 01. Use one lock icon

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [One icon and a portable vault key](../spec.md)

## Outcome

A User sees the same lock on the setup page, sidebar, browser tab, installed app, and extension.

## Current evidence

| Place                   | Source                                         | Shows                             |
| ----------------------- | ---------------------------------------------- | --------------------------------- |
| Browser tab             | `src/lib/assets/favicon.svg`                   | White outlined lock on slate tile |
| Setup and unlock page   | `src/routes/+page.svelte:148`                  | Safe (Lucide `Vault`)             |
| Sidebar brand           | `src/routes/(app)/layout/NavSidebar.svelte:48` | Safe (Lucide `Vault`)             |
| Installed web app       | `static/icon256x256.png`                       | Solid slate lock, no tile         |
| Extension toolbar       | `extension/icon256x256.png`                    | **ID card**                       |
| Extension field buttons | `src/extension/content.ts:56`                  | Outlined lock                     |
| Not referenced          | `src/lib/assets/icon256x256.png`               | White outlined lock on slate tile |

Paths are relative to `apps/password-manager`.

## Scope

- Treat `favicon.svg` as the source mark. Its lock matches the Lucide `Lock` outline.
- Use Lucide `Lock` for the setup page and sidebar brand.
- Generate the web and extension PNGs from `favicon.svg`. Delete the unreferenced copy.
- Add 192px, 512px, and maskable icons to the web manifest, as Logger does.
- Keep the safe for the **Vault** navigation item. It names a section, not the app.

Non-goals: color or brand redesign, and other apps' icons.

## Acceptance

- [ ] Every row above shows the same lock, checked in light and dark mode.
- [ ] No app-identity use of the `Vault` glyph and no unreferenced icon file remains.
- [ ] The web manifest and extension manifest reference existing files with correct sizes.
- [ ] Package `check`, `lint`, and `test` pass, along with the offline and extension browser suites.
