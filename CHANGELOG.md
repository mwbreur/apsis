# Changelog

All notable changes to Orbit and the Orbit Console are documented here.

## Unreleased

### Added

- Read-only Tauri 2 + SvelteKit desktop console (`gui/`) for browsing repositories
  and pull requests, with an `orbit review --dry-run` bridge. The console never
  writes to GitHub; the Python engine remains the only writer.
- New dashboard-inspired artwork: `gui/banner.png`, the dashboard reference
  `gui/brand/dashboard.jpg`, and matching icon/logo palette assets.
- README screenshots and brand references for the console.

### Changed

- Console theme moved to the darker dashboard palette (`#0b1020` canvas,
  `#121a28` panels, `#223044` borders) with cyan-blue accents.
- Banner rebuilt around the dashboard reference image.