# Apsis Console UI redesign blueprint

**Status:** implementation guide for the Console GUI work tracked in issues [#66](https://github.com/mwbreur/apsis/issues/66), [#67](https://github.com/mwbreur/apsis/issues/67), [#68](https://github.com/mwbreur/apsis/issues/68), [#69](https://github.com/mwbreur/apsis/issues/69) and [#70](https://github.com/mwbreur/apsis/issues/70).

This document defines the target experience and acceptance approach. It is not a claim that the proposed UI behavior has already been implemented.

## Product direction

Apsis Console should feel like a focused, reliable engineering operations workspace: calm, information-dense without being cramped, predictable, keyboard-accessible and honest about the source and freshness of every status.

The UI must distinguish three kinds of information:

1. **Live GitHub data** — repository, PR, branch, label and check information retrieved from GitHub.
2. **Local Console state** — preferences, pane widths and locally persisted review history.
3. **Engine-evaluated results** — output produced by an actual Apsis engine invocation, including the policy source/revision used.

Never style demo, cached, stale, unavailable or synthetic data as if it were a current authoritative result.

## Information architecture

Use a small, stable primary navigation with destinations that all have real behavior:

- **Overview** — meaningful review activity and operational status.
- **Repositories** — repository discovery, filtering and selection.
- **Pull requests** — PR queue for the selected repository, with lifecycle/check filters.
- **Review history** — searchable, filterable evidence timeline.
- **Policies** — trusted policy sources, resolved revisions and verified drift results.
- **Settings** — connection, GitHub Enterprise host, engine and model preferences.

Repositories and Pull Requests may be views within the workspace, but their navigation actions must focus the correct pane and expose the destination on narrow layouts. Settings should open the settings experience rather than merely changing a selected navigation label.

Keep account identity, connection health and app version in the application frame. On compact widths, move secondary actions into an accessible overflow/menu rather than hiding their only entry point.

## Desktop workspace

At wide desktop sizes, use the three-pane workspace:

1. **Repository pane** — searchable repository list, visibility filters, sort, selected state and pagination.
2. **PR pane** — selected repository context, lifecycle/check filters, sort, refresh and paginated PR rows.
3. **Detail pane** — PR identity and lifecycle, branch refs, change summary, checks, dry-run controls/output and description.

Pane resizing should be discoverable and precise. Provide a visible hover/focus affordance, keyboard operation, correct separator semantics and viewport-aware min/max widths. Persist widths only after validation against the current window size. A saved width must never make the main content unreachable.

## Responsive behavior

Do not solve small-window layouts by hiding core panes.

- **Wide desktop (>= 1200px):** three-pane layout where space permits.
- **Compact desktop/tablet (768–1199px):** repository picker plus PR list, with detail shown as a dedicated view/drawer or a deliberate overlay.
- **Narrow (< 768px):** one primary pane at a time. Provide explicit Back, repository selection and PR-detail navigation controls.

These are initial design targets, not rigid breakpoints. Validate against real content and window resizing. Keep touch targets comfortable and prevent horizontal page overflow.

## Visual system

Centralize tokens in shared styles instead of accumulating page-specific overrides.

### Typography
- Use a readable UI type scale; body and control text should generally be 13–14px or larger.
- Use clear title, section, body and metadata hierarchy.
- Avoid using tiny uppercase text for every panel heading.
- Use tabular numerals for counts, PR numbers, durations and metrics where helpful.

### Color and status
- Keep the current dark palette as a starting point, but tune contrast and surface separation.
- Define semantic tokens for success, failure, warning, pending, neutral, focus and disabled.
- Never rely on color alone: pair status color with text and/or a shape/icon.
- Either implement a deliberate light theme or explicitly state that dark mode is the supported theme.

### Spacing and surfaces
- Define a consistent spacing scale, panel padding, border, radius and elevation.
- Use restrained surfaces; avoid nesting many bordered cards.
- Give empty, loading, error, stale and no-permission states a consistent presentation.
- Keep long repository names, refs, labels, URLs and command output readable without breaking the layout.

### Components
Standardize buttons, inputs, selects, badges, cards, list rows, banners, dialogs, tables and code-output panels. Use a consistent icon set rather than emoji for primary navigation.

## Settings experience

Organize settings into clear groups with a short explanation of scope:

- GitHub identity, credential validity, host profile and repository permissions.
- Engine executable, arguments and workspace.
- Model provider, endpoint, model names, temperature and API-key status.
- Appearance and accessibility preferences when supported.

Show validation close to the field, distinguish saved from unsaved changes, and make destructive credential removal explicit. Dialogs must support Escape, focus trapping, initial focus, focus restoration, and sensible behavior when clicking outside (or deliberately prevent outside dismissal).

## Policy and enterprise trust

Policy screens must clearly identify whether data is live, locally configured, demo-only or unresolved.

- Show trusted source, immutable revision, evaluation time and scope.
- Show evidence for each violation and distinguish unknown from pass/fail.
- Do not let PR-controlled configuration become the trusted policy used to evaluate that PR.
- Do not present placeholder/hard-coded drift as real governance output.
- Keep RBAC and authorization decisions in the trusted service/engine boundary, not in client-only UI flags.

## Accessibility and interaction

Target WCAG 2.2 AA for supported screens:

- Semantic landmarks, headings, labels and button names.
- Full keyboard access and visible focus.
- Dialog focus management and Escape behavior.
- Contrast-safe text, controls and status indicators.
- Reduced-motion support for shimmer/pulse effects.
- Screen-reader announcements for async loading, completion and errors.
- No keyboard-only dead ends in pane splitters, menus or drawers.

## Verification matrix

Capture and review screenshots at 1440x900, 1280x800, 1024x768, 768x1024 and 390x844. Test the same key flows at each relevant size:

- Navigate to every primary destination.
- Select/change repositories and open/close PR details.
- Resize panes with pointer and keyboard.
- Refresh, paginate and recover from failed requests.
- Open, validate, save and close Settings.
- Inspect policy source/revision and unknown/error states.
- Use the application without a mouse.

CI should run unit tests, Svelte/type checks, production build, Playwright E2E and axe accessibility scans. E2E and accessibility tests must run as actual required CI jobs, not just exist in the repository.

## Suggested delivery order

1. **Correctness first:** fix dead navigation and remove fabricated policy results.
2. **Responsive access:** implement repository and detail navigation for compact windows.
3. **Test enforcement:** execute E2E and axe in CI, then add viewport coverage.
4. **Visual system:** centralize tokens and standardize the application frame, page headers, lists, cards, settings and status states.
5. **Polish:** add theme preference if supported, reduced-motion refinements, keyboard improvements and screenshot review.

A release should not claim the Console redesign complete until the acceptance criteria in the linked issues pass on the actual built desktop app.
