# Windows Distribution & Signing

## Current state

| Channel | Signing & trust | Status |
|---|---|---|
| **Microsoft Store MSIX** ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `x64`) | Signed by Microsoft after Partner Center certification; no Azure subscription or CA certificate required. | **Live & recommended** (`#252`, `R8.9`) |
| **Standalone `.msi` installers** (`x64`, `arm64`) | Ship **unsigned** on GitHub Releases, covered by `SHA256SUMS.txt` and Sigstore attestations ([verifying downloads](../reference/get-started.md#verifying-downloads)). | Secondary download; SmartScreen **More info → Run anyway** (may be blocked by Smart App Control or managed PCs) |

## Microsoft Store MSIX workflow

The [`Windows Store package`](../../.github/workflows/windows-store.yml) workflow builds an unsigned `x64` `.msix` for Partner Center submission (Microsoft signs the package on certification):

1. Run **Actions → Windows Store package → Run workflow** with a 4-part monotonically increasing Store version (`>= 1.0.0.0`, ending in `.0`; independent of the Cargo version).
2. Download the **`curvebook-store-x64`** artifact, extract the `.msix`, and upload it under **Partner Center → CurveBook → Packages**.
3. Public Store identity lives in [`packaging/windows/store-identity.json`](../../packaging/windows/store-identity.json) (`JakobSture.CurveBook`, `CN=8373FC7D-82BB-4F48-BE69-7A5260B5630A`, publisher display name `Jakob Sture`); these are public identifiers, not signing credentials.

## Authenticode signing for standalone `.msi` (`R8.11`)

Standalone `x64` and `arm64` `.msi` installers are built by [`packaging/windows/package.ps1`](../../packaging/windows/package.ps1) in [`.github/workflows/release.yml`](../../.github/workflows/release.yml) (signing steps are guarded against weekly scheduled runs). If/when CA-trusted Authenticode signing is added under [`R8.11`](../ROADMAP.md#r811-windows-authenticode-signing-after-beta):

- Store signing credentials (Azure Trusted Signing via OIDC or a hardware/cloud-held CA certificate — never a self-signed cert) in a protected GitHub `release` environment with required reviewers, never repository-wide secrets.
- Sign `curvebook.exe`, `curvebook-cli.exe`, and each `.msi` (`x64`, `arm64`) with SHA-256 and RFC 3161 timestamps, verify every signature in CI (`signtool verify /pa` / `Get-AuthenticodeSignature`), and fail closed if credentials are missing on non-Alpha runs.
- Verify publisher trust and SmartScreen / Smart App Control behaviour on clean Windows 11 machines ([`R10.24`](../ROADMAP.md#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), then update [`releasing.md`](releasing.md) and [`get-started.md`](../reference/get-started.md).

## References

- [MSIX Store signing & versioning rules](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements#code-signing-for-microsoft-store-submissions)
- [Windows Authenticode & SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)
