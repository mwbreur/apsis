# Changelog

All notable changes to Orbit and the Apsis Console are documented here.

## Unreleased

### Added

- Read-only Tauri 2 + SvelteKit desktop console (`gui/`) for browsing repositories
  and pull requests, with an `orbit review --dry-run` bridge. The console never
  writes to GitHub; the Python engine remains the only writer.
- Apsis brand assets extracted from the brand sheet: app icon, primary logo, and
  GitHub repository banner (`gui/icon.png`, `gui/static/logo.png`, `gui/banner.png`).
- README screenshots and brand references for the console.
- Rebuilt desktop installer as `Apsis Console_0.1.0_x64-setup.exe`.

### Changed

- Console rebranded to Apsis and moved to the darker dashboard palette (`#0b1020` canvas,
  `#121a28` panels, `#223044` borders) with cyan-blue accents.
- Banner and logo now use the extracted brand-sheet artwork.