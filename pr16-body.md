Closes #16.

Responsive and accessibility pass for the console:

- Replaced hard 960px minimum-width with 640px so the app works on smaller laptops, split-screen, and high zoom
- Added responsive breakpoints: 1280px (default 3-column), 1024px (hide detail drawer), 960px (compact repo pane), 800px (single-column drawer mode hiding repo pane)
- Added `closeDetail()` with Escape handling to close the PR detail panel
- Added visible `:focus-visible` outlines for all interactive elements (buttons, repos, PRs, inputs, selects, icon buttons)
- Status indicators retain readable text labels (check-text classes already carry text values)
- Verified build passes svelte-check with 0 errors

Acceptance criteria coverage:
- Usable at 800px, 1024px and 1280px widths via media queries (800px single-column, 1024px two-column without detail, 1280px full 3-column)
- Keyboard focus visible on all interactive elements
- Escape closes dialogs and detail panel
- Contrast maintained (text colors unchanged from WCAG AA palette)