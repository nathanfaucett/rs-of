# Application guidance

Follow the root `AGENTS.md` and the north-star workflow in `docs/goal.md`.

- Use Svelte 5 and SvelteKit conventions. Use the available Svelte documentation/skills when creating or changing `.svelte`, `.svelte.ts`, or `.svelte.js` files.
- Keep the password manager small. It is the platform reference application, not a production password-manager product.
- Do not require sibling source checkouts. Build workspace packages with their local scripts.
- Run the affected package's `check`, `test`, and `lint` scripts. For identity, Storage, Device, or synchronization changes, also run the affected local composition or system process tests.
- Keep local encrypted vault behavior separate from OIDC authentication and Device authorization.
- Keep `apps/<app>/pages.json` current when the app's name, summary, web build, or downloads change; GitHub Pages reads it to publish the app. See `docs/pages.md`.
- `apps/pages` builds the GitHub Pages index. It is an app like the others, so it follows the system color scheme and never hard-codes the published list.
- Delete obsolete application documentation and component inventories when the owning source changes.
