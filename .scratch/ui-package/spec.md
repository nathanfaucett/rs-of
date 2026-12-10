# Shared UI package (`@ofsdk/ui`)

Status: ready-for-agent

## Problem Statement

The two Applications (the platform reference password manager and the main `of`
app) each carry a near-identical copy of the same design tokens, base
stylesheet, and presentational components (Alert, Card, Field, Page,
PageHeader). The copies have already drifted in small ways (Field markup, flex
rules, base-CSS details), so the Applications no longer share one look and feel
by construction. These hand-rolled components are badly designed: Field
hand-rolls its own id, `aria-describedby`, and `aria-invalid` wiring, and every
interactive concern is re-implemented ad hoc instead of using a maintained,
accessible primitive. Any visual fix or new component must be made twice and
can silently diverge again. There is no shared foundation on which to build
future interactive components (dialogs, selects, menus) with consistent
keyboard, focus, and screen-reader behavior.

## Solution

Create a single workspace UI package, `@ofsdk/ui`, that owns the design tokens,
the shared base stylesheet, and the shared components, and that builds those
components on shadcn's UI SDK (`@ui-sdk/core` headless behaviors plus
`@ui-sdk/svelte` Svelte 5 bindings) instead of our own hand-rolled markup.
Where the SDK ships a primitive (Field, Input, Label, Button, Dialog, and so
on), we use it and style it with our tokens; purely presentational components
(Alert, Card, Page, PageHeader) are reimplemented as clean styled markup over
the shared tokens rather than carried over as-is. Both Applications consume
tokens, styles, and components from `@ofsdk/ui`, and their duplicated local UI
directories are deleted. The result is one source of truth for look and feel
built on a maintained, accessible headless foundation: a change made once in
`@ofsdk/ui` reaches both Applications, and new interactive components reuse
SDK primitives instead of new hand-rolled logic.

## User Stories

1. As an Application developer, I want one package that exports the design
   tokens, so that both Applications resolve the same light and dark palette
   from a single definition.
2. As an Application developer, I want the shared base stylesheet in the
   package, so that typography, scrollbars, focus rings, form controls, button
   classes, field classes, table classes, and value classes are identical in
   both Applications.
3. As an Application developer, I want Field built on the UI SDK's field
   primitive, so that a form control's label, required marker, description, and
   validation issues are associated with the control by a maintained,
   accessible implementation instead of our hand-rolled ARIA wiring.
4. As an Application developer, I want interactive components to come from UI
   SDK primitives wherever the SDK provides one, so that keyboard, focus, and
   screen-reader behavior is correct by default and not re-implemented ad hoc.
5. As an Application developer, I want Alert and Card reimplemented as clean
   styled markup over the shared tokens, so that info, success, warning, and
   danger messaging and titled content sections are consistent across
   Applications without carrying over the old hand-rolled versions.
6. As an Application developer, I want Page and PageHeader reimplemented over
   the shared tokens, so that page width, page titles, descriptions, and header
   action areas are laid out identically in both Applications.
7. As an Application developer, I want to import these from `@ofsdk/ui`, so
   that I can delete the duplicated local UI directory in each Application.
8. As an Application developer, I want a class-merge utility from the package,
   so that I can compose component classes without adding a new third-party
   dependency.
9. As an Application developer, I want the headless UI SDK available through
   the package, so that future interactive components get keyboard, focus, and
   ARIA behavior without re-implementing it.
10. As an Application developer, I want app-specific styling (extension popup
    sizing in the password manager, select dropdown arrows and responsive
    tables in the main app) to remain in each Application, so that only the
    genuinely shared look and feel is centralized.
11. As an Application developer, I want existing look and behavior preserved
    from the user's point of view, so that replacing our components with
    SDK-based ones changes the implementation, not how the Applications appear
    or act.
12. As an Application developer, I want the package to build and type-check
    like the existing headless package, so that it fits the current workspace
    tooling and conventions.
13. As a maintainer, I want a single place to fix a visual or accessibility
    bug, so that I do not have to edit two copies and risk divergence.
14. As a maintainer, I want the UI SDK's beta status recorded, so that I expect
    API churn and pin the dependency deliberately.
15. As a User of either Application, I want the same colors, spacing, and
    control styling in both, so that the product feels unified.
16. As a keyboard and screen-reader User, I want form controls and alerts to
    keep their labels, descriptions, error announcements, and roles after the
    rebuild, so that accessibility does not regress and ideally improves.

## Implementation Decisions

- New workspace package `@ofsdk/ui` under `packages/`, packaged like the
  existing `@ofsdk/svelte-headless` package (Svelte 5 as a peer dependency,
  compiled to `dist` with `svelte-package`, validated with `publint`).
- Foundation is shadcn's UI SDK: `@ui-sdk/core` for headless behaviors
  (keyboard, focus, ARIA) and `@ui-sdk/svelte` for the Svelte 5 bindings.
  Latest published line is `0.1.0-beta.24`; the Svelte peer requirement
  (`>=5.33`) is satisfied by the workspace's existing Svelte `^5.56.x`.
- Components are built on UI SDK primitives wherever the SDK ships one. Field
  is rebuilt on the SDK field primitive (label, description, error association,
  required and invalid state), replacing the current hand-rolled
  id/`aria-describedby`/`aria-invalid` logic. The same applies to later
  interactive components (Input, Label, Button, Dialog, and so on).
- Purely presentational components (Alert, Card, Page, PageHeader) are
  reimplemented as clean styled markup over the shared tokens rather than moved
  verbatim; there is no SDK behavior to reuse for these, so they stay simple.
- Design tokens move into the package unchanged. They were already identical
  between the two Applications, so the token values, the `.dark` class
  strategy, and the Tailwind v4 `@theme inline` mapping are preserved as-is.
- The shared base stylesheet moves into the package, covering typography,
  scrollbars, focus visibility, form-control styling, the button class family,
  field classes, table classes, and the inline value class.
- App-specific CSS stays in each Application: the password manager keeps its
  extension-popup sizing and minimum-height rules; the main app keeps its
  select dropdown-arrow styling and container-query responsive tables.
- The package exports a small `cn` class-merge helper implemented without any
  new third-party dependency, matching the workspace's minimal-dependency
  convention.
- Both Applications rewire their imports from the local `$lib/ui` module to
  `@ofsdk/ui`, and the duplicated local `src/lib/ui` directories are deleted.
- The button styling remains CSS classes (`.btn`, `.btn-primary`, etc.) in the
  shared stylesheet for this pass; when a Button component is introduced it is
  built on the SDK button primitive, not new hand-rolled logic.
- `@ofsdk/svelte-headless` is left unchanged and continues to own state
  utilities. `@ofsdk/ui` owns components, tokens, and base styles, and the UI
  SDK is the headless behavior layer for all interactive components going
  forward.
- Compatibility: the project is unreleased, so the import-path change is made
  directly with no compatibility shims or dual implementations. Persisted data
  and wire protocols are unaffected because this is a pure frontend move; no
  migrations are needed.
- Documentation: the workspace package table in `packages/README.md` gains the
  new package, and the package README notes that the UI SDK's own shipped docs
  should be read before building new components on it.

## Testing Decisions

- A good test asserts external behavior only: that the package's exports
  resolve, that components render the expected markup and ARIA wiring, and
  that the Applications are unchanged in behavior. Tests must not assert
  implementation details or file layout.
- Single highest seam: the two existing Applications. The rebuild is verified
  through their current suites rather than a new parallel harness inside the
  package. If those suites pass after the import rewiring, behavior is
  preserved.
- The password manager's existing component test that mounts Field together
  with real inputs is the key behavioral guard for the Field ARIA contract
  (label association, description, invalid state, required marker), now
  supplied by the SDK field primitive instead of our own logic.
- Each Application's `check` (svelte-check), `lint`, `test`, and `build`
  scripts run to confirm imports resolve and types hold against the package.
- Browser-facing qualification follows the repo rule that unit tests alone are
  insufficient: the password manager's offline and extension Playwright
  configurations, and the main app's unit configuration, are run as the
  acceptance gate for the consuming Applications.
- The package itself gets `check`, `lint`, and `prepack` (svelte-package plus
  publint) mirroring `@ofsdk/svelte-headless`, so it type-checks and packages
  cleanly.
- Prior art: the password manager's Field-mounting component test (Svelte
  `mount`), and `@ofsdk/svelte-headless`'s `prepack`/`check` scripts.

## Out of Scope

- Adding new components beyond parity (for example consolidating each app's own
  Modal/Dialog, Notification, or vault-specific components); those remain in
  their owning Applications. A shared Button component is likewise deferred;
  only the components the two Applications already share are rebuilt.
- Changing any design-token values or rebranding the palette; tokens are moved
  byte-identical.
- Publishing `@ofsdk/ui` to npm.
- Any change to persisted data, public APIs, or wire protocols.

## Further Notes

- The UI SDK is in beta (`0.1.0-beta.24`), so its APIs may still change; the
  dependency should be pinned deliberately and upgraded with care. Its own
  documentation ships inside the installed package and should be consulted
  before building new components on it.
- Our current hand-rolled components are treated as badly designed and are
  replaced with SDK-based implementations rather than preserved; the SDK field
  primitive now owns the accessibility wiring that Field used to hand-roll.
- This is enabling work for the Applications on the product path in
  `docs/goal.md`; it does not itself implement a product milestone.

## Comments

Implemented on `integration/ui-package` in 8aaab641; tickets 01-05 resolved.
One source of truth for tokens, base styles, and the five shared components,
with Field on the UI SDK field primitive; both apps consume `@ofsdk/ui` and
their local `src/lib/ui` copies are deleted.

Breaking-change pass 2 (working tree on `main`, after 940663cf): the apps no
longer define any primitives or custom CSS. `@ofsdk/ui` now ships the base set
of shadcn/ui-sdk primitives as styled wrappers — Button, Checkbox,
CheckboxGroup, Dialog, Field, Input, Label, Select, Textarea — and both apps
use them for every interactive control (188 buttons, all text inputs, selects,
textareas, checkboxes including the `bind:group` permission list via
CheckboxGroup; only the native file input in RestoreBackup stays raw because
`bind:files` is native-only). App `.css` files and `<style>` blocks are gone;
`base.css` only overrides element tags where no primitive exists (box reset,
viewport, `html.extension*`, scrollbars, typography, `:focus-visible`), with
all component styling in `@layer components` classes. The extension popup
sizing, select arrow, and responsive-table rules moved into `base.css`.
Verified: `@ofsdk/ui` check/lint/prepack clean; app check/lint show only
pre-existing errors; app tests 60/60, password-manager tests 130/130, PM
Playwright offline 3/3 and extension 2/2, both apps build.
