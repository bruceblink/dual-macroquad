# Dual Linux development bundle

This is an unsigned, unpublished development artifact. It is not an approved
GitHub Release. Do not distribute it as a stable or preview release.

## Requirements

Linux x86_64 with GNU libc and compatible dynamic libraries. Consult
BUILD.json for the actual build host, direct shared-library names and GLIBC
symbol versions of both binaries. Those requirements are observations, not
a validated minimum distribution version. The graphical client needs a
working X11/GL environment and compatible audio runtime. For isolated baseline bundles, BUILD.json also records builder_baseline; consult the separately bound target-runtime evidence. Wayland, other Linux
distributions, other architectures, macOS and Windows are not established.

## Install and run

Keep the original binary archive, matching source archive and SHA256SUMS
together. Verify checksums and the package using the repository's
scripts/package_native.py verify command. These hashes detect corruption,
not authenticity. Extract the binary archive into a separate versioned
directory under your own account; do not install system-wide or overwrite
a previously working installation.

From the extracted directory:

    ./bin/dual-client

For local networking start the Relay in one terminal:

    ./bin/dual-relay 127.0.0.1:4100

Start two clients and press 5 on both windows. Escape returns to local mode.
Only loopback addresses are supported. Do not expose the Relay publicly.

No JVM, source checkout or Cargo is required to run the extracted binaries.
Use ldd on the trusted local binaries to diagnose missing direct dynamic
libraries. Runtime graphics/audio dependencies also need to be available.
Keep the previous version directory for rollback; remove a development
bundle by deleting only its extracted directory.

## Source and license

LICENSE is the project's AGPL-3.0 license. The separate source archive is
the exact Git revision used for this build, including Cargo.lock. The
DEPENDENCIES.json inventory lists resolved target dependency metadata; it
does not replace third-party license/notice obligations. Formal distribution
requires review of complete corresponding source, third-party licenses,
platform requirements, smoke evidence, and the repository Release policy.
