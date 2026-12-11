# Windows Distribution & Signing

## Current state

| Channel | Signing & trust | Status |
|---|---|---|
| **Microsoft Store MSIX** ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `x64`) | Signed by Microsoft after Partner Center certification; no Azure subscription or CA certificate required. | **Live & recommended** (`#252`, `R8.9`) |
| **Standalone `.msi` installers** (`x64`, `arm64`) | Authenticode-signed with RFC 3161 timestamps via Certum Cloud (`R8.11`) on GitHub Releases from `v0.1.0-beta.4` onward, covered by `SHA256SUMS.txt` and Sigstore attestations ([verifying downloads](../reference/get-started.md#verifying-downloads)). | Secondary download (`#290`, `#300`, `R8.11`); Microsoft Store remains recommended for automatic updates and managed PCs |

## Microsoft Store MSIX workflow

The [`Windows Store package`](../../.github/workflows/windows-store.yml) workflow builds an unsigned `x64` `.msix` for Partner Center submission (Microsoft signs the package on certification):

1. Run **Actions → Windows Store package → Run workflow** with a 4-part monotonically increasing Store version (`>= 1.0.0.0`, ending in `.0`; independent of the Cargo version).
2. Download the **`curvebook-store-x64`** artifact, extract the `.msix`, and upload it under **Partner Center → CurveBook → Packages**.
3. Public Store identity lives in [`packaging/windows/store-identity.json`](../../packaging/windows/store-identity.json) (`JakobSture.CurveBook`, `CN=8373FC7D-82BB-4F48-BE69-7A5260B5630A`, publisher display name `Jakob Sture`); these are public identifiers, not signing credentials.

## Authenticode signing for standalone `.msi` (`R8.11`)

Standalone `x64` and `arm64` `.msi` installers are built by [`packaging/windows/package.ps1`](../../packaging/windows/package.ps1) and signed by [`packaging/windows/sign.ps1`](../../packaging/windows/sign.ps1) inside the approval-gated `windows-sign` job (`environment: release`) of [`.github/workflows/release.yml`](../../.github/workflows/release.yml). Signing steps are guarded against weekly scheduled runs and manual Alpha runs.

`sign.ps1` supports three Authenticode backends (checked in order):

1. **PFX certificate** (`WINDOWS_CERTIFICATE`, optional `WINDOWS_CERTIFICATE_PASSWORD`),
2. **Azure Trusted Signing** (`AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_CERT_PROFILE`),
3. **Certum Code Signing in the Cloud / SimplySign** (`CERTUM_EMAIL`, `CERTUM_TOTP_SECRET`, optional `CERTUM_CARD`, optional `CERTUM_ALIAS`), invoked through pinned `ebourg/jsign` (`--storetype CERTUMCLOUD`) with credentials passed via `env:` (never argv) and RFC 3161 timestamping (`http://time.certum.pl`, fallback `http://timestamp.digicert.com`).

### Configuring Certum Cloud signing in GitHub Actions

Store all signing credentials strictly inside **Settings → Environments → `release`** (with required reviewers enabled and deployment branches/tags restricted to `main` and `v*` — never as repository-wide secrets):

| Kind | Name | Value |
|---|---|---|
| Environment secret | `CERTUM_EMAIL` | Certum SimplySign account email |
| Environment secret | `CERTUM_TOTP_SECRET` | Base32 HMAC-SHA256 TOTP seed (or full `otpauth://...` URI) from the SimplySign pairing QR code — treat as a private key |
| Environment secret *(optional)* | `CERTUM_CARD` | 16-digit virtual card number (only needed if the account holds multiple active cards) |
| Environment secret *(optional)* | `CERTUM_ALIAS` | Certificate CN or SHA-1 fingerprint prefix (only needed if the card holds multiple certificates) |
| Environment variable | `WINDOWS_SIGNING_ENABLED` | `true` (enforces fail-closed signing on non-Alpha releases) |

Operational notes:

- `jsign-tool` builds `jsign.jar` in an unprivileged `ubuntu-24.04` job (zero secrets) from a pinned `ebourg/jsign` commit, pinned SHA-256 Temurin JDK, and pinned SHA-512 Apache Maven, and verifies its exact reproducible SHA-256 digest. `windows-sign` never runs Maven or downloads from Maven Central; it re-verifies the pinned `jsign.jar` SHA-256 fail-closed before passing `CERTUM_TOTP_SECRET` via `env:` (with derived `$seed` and `email|$seed` explicitly masked via `::add-mask::`).
- `windows-sign` sets `max-parallel: 1` because Certum accepts each 30-second TOTP code only once; `x64` and `arm64` therefore never authenticate concurrently. `package.ps1` shares a temporary Jsign OAuth token cache across the `.exe` and `.msi` signing calls within each architecture job and deletes that cache directory in `finally`.
- Every signed `curvebook.exe`, `curvebook-cli.exe`, and `.msi` is verified immediately in `windows-sign` via both `signtool.exe verify /pa /v` and `Get-AuthenticodeSignature` (requiring `Status == Valid` and an RFC 3161 `TimeStamperCertificate`), and verified again after MSI installation on clean `windows-latest` / `windows-11-arm` VMs via `packaging/windows/smoke-test.ps1 -RequireSigned`.
- Verified on clean Windows 11 `x64` and `arm64` machines with `v0.1.0-beta.4` (2026-12-11): both signed `.msi` installers ran cleanly without SmartScreen blocks and displayed the Certum Open Source Developer publisher. [`releasing.md`](releasing.md), [`get-started.md`](../reference/get-started.md), and [`troubleshooting.md`](../reference/troubleshooting.md) reflect signed `.msi` status.

## References

- [MSIX Store signing & versioning rules](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements#code-signing-for-microsoft-store-submissions)
- [Windows Authenticode & SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)
