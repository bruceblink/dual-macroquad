# Dual Windows x64 portable development bundle

Unsigned, unpublished development artifact. This is not an approved installer,
signed executable or GitHub Release. Do not bypass SmartScreen or change
security settings to run it.

## Candidate system

Native Windows x64 (MSVC ABI). Test on Windows 11 x64 first. PE header OS and
subsystem versions are structural observations, not validated minimum Windows
versions. Windows 10, ARM64, 32-bit Windows, Wine and other environments are
not established. The intended CRT policy is static MSVC; the executable
import inventory must still be checked and native loader behavior tested.

## Install and run

Keep the binary ZIP, exact source archive and SHA256SUMS together. Verify with
scripts/package_windows.py verify and the independently checked full Git
revision. Extract into a new user-owned directory, not a system folder.

In PowerShell, from the extracted directory:

    .\bin\dual-client.exe

For local networking, start Relay in another terminal:

    .\bin\dual-relay.exe 127.0.0.1:4100

Start two game processes and press 5 in each window. Both sides must press R
after a terminal result to authorize reset. Escape returns to local mode.
Ctrl+C stops the Relay. Only loopback networking is supported.

No Rust/Cargo or JVM is required to run a valid extracted package. If Windows
blocks launch, reports a missing DLL or rejects the binary, record the actual
error and stop; do not download individual DLLs from untrusted sites.

## Source and release limits

The source archive identifies the exact committed project source. BUILD.json
records the build and PE import facts. DEPENDENCIES.json records target
Cargo metadata, not a completed SBOM or legal review. Corresponding source,
third-party notices, system libraries and assets remain pending. No
Authenticode, MSI, MSIX, Store submission or public release is authorized.
