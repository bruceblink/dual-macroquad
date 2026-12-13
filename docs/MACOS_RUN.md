# Dual macOS Apple Silicon development bundle

This is a local development App Bundle. Ad-hoc signatures do not establish
developer identity or notarization. Do not distribute as a preview or stable
release or disable system security protections to run it.

## Candidate system

Native arm64 macOS, deployment target 13.0. This target is a build contract,
not an experimentally established minimum OS version. The actual supported
OS/device range requires native acceptance. Intel, Universal binaries and
physical-device behavior are not established.

## Local use

Keep the archive, source archive and SHA256SUMS together. Verify on the
native Mac using the repository's scripts/package_macos.py verify --native
command with the independently checked full Git revision. Extract into a
new user-owned directory. Do not overwrite a known-good installation.

Open Dual.app normally from Finder or:

    open -n ./Dual.app

For local networking, start the bundled Relay in a Terminal from the
extracted directory:

    ./Dual.app/Contents/MacOS/dual-relay 127.0.0.1:4100

Start two independent game instances (open -n) and enter online mode with
5 on both windows. Both sides use the same keyboard/mouse controls. Both
must press R after a terminal result to reset. Escape returns to local
mode; Ctrl+C stops the Relay. The network prototype is loopback-only.

No JVM or Cargo is needed to run extracted binaries. If macOS refuses
launch or signatures fail, record the error and stop. Do not bypass
Gatekeeper or alter quarantine/security settings.

## Source and limits

The separate Git source archive and lockfile identify the corresponding
project revision. The dependency inventory records target-resolved Cargo
metadata; license, assets, system libraries and corresponding-source review
remain pending. No trusted signing identity, notarization, DMG, PKG, Mac
App Store submission or public Release is authorized by this package.
