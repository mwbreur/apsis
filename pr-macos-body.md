Per request: macOS will keep failing in the main release workflow due to environment-specific issues, so it is moved to a separate workflow (.github/workflows/macos.yml) triggered on tag push and workflow_dispatch.

The main release workflow now builds Linux AppImage and Windows NSIS only. macOS builds separately with its own SHA256 checksums and artifact upload.