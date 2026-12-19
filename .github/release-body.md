## Apsis v0.0.8

### Downloads
* **Linux (AppImage)**: `apsis-*-linux-x86_64.AppImage` — `sha256sum -c SHA256SUMS.txt`
* **Windows (NSIS installer)**: `Apsis Setup.exe` — `certutil -hashfile "Apsis Setup.exe" SHA256`

### Verification
All artifacts are signed and have SBOM/provenance attestations. Checksums ensure integrity.

### Known limitations
* NSIS installer does not include auto-update support in this release series
* macOS notarization status depends on Apple infrastructure availability
* Linux AppImage requires execute permission: `chmod +x *.AppImage`
