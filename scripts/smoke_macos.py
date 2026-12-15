#!/usr/bin/env python3
"""Isolated startup smoke of a verified Apple Silicon development App Bundle.

No input injection, privacy permission prompts, screen capture, or release approval.
Exit 0: sustained visible-window/process smoke passed; 1: failure; 2: blocked.
"""
import argparse
import json
import math
import os
import platform
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import package_macos as mac
import package_native as native

PROBE = Path(__file__).with_name("macos_window_probe.swift")


class DesktopUnavailable(Exception):
    pass


def parse_windows(raw):
    windows = json.loads(raw)
    if not isinstance(windows, list):
        raise ValueError("invalid window list")
    result = {}
    for window in windows:
        if not isinstance(window, dict) or set(window) != {"id", "width", "height"}:
            raise ValueError("invalid window metadata fields")
        ident = window["id"]
        dims = [window["width"], window["height"]]
        if (type(ident) is not int or ident <= 0 or ident in result
                or any(type(v) not in (int, float) or not math.isfinite(v) or v <= 0
                       for v in dims)):
            raise ValueError("invalid window identity or dimensions")
        result[ident] = window
    return result


def probe_windows(executable, pid):
    proc = subprocess.run([str(executable), str(pid)], capture_output=True, text=True, timeout=5)
    if proc.returncode == 2:
        raise DesktopUnavailable("WindowServer unavailable")
    if proc.returncode != 0:
        raise ValueError(f"window probe failed: {proc.stderr.strip()}")
    return parse_windows(proc.stdout)


def observe(process, probe, timeout, *, clock=time.monotonic, sleep=time.sleep):
    """Require continuity of a single visible window for at least one second."""
    deadline = clock() + timeout
    first_seen = {}
    while clock() < deadline:
        if process.poll() is not None:
            raise ValueError(f"client exited before sustained window: {process.returncode}")
        windows = probe(process.pid)
        now = clock()
        if now >= deadline:
            break
        first_seen = {ident: first_seen.get(ident, now) for ident in windows}
        for ident, start in first_seen.items():
            if now - start >= 1.0:
                if process.poll() is not None:
                    raise ValueError("client exited during observation")
                return windows[ident]
        sleep(min(0.25, max(0.0, deadline - now)))
    raise ValueError("no sustained visible client window before timeout")


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def stage_app(directory, root, revision):
    # Freeze both archives in the private staging directory before verifying,
    # so the report and the executed payload refer to the same bytes.
    name, sums = mac.checksums(directory)
    frozen = root / "archives"
    frozen.mkdir()
    for filename in (*sums, "SHA256SUMS"):
        shutil.copyfile(directory / filename, frozen / filename)
    if mac.checksums(frozen) != (name, sums):
        raise ValueError("archive identity changed during staging")
    info = mac.verify(frozen, revision, native_check=True)
    archive = frozen / (name + ".tar.gz")
    files = mac.read_bundle(archive, name)
    # Rebind the executable and other payloads to the verified metadata before
    # staging; no raw tar extraction and no execution from an installed app.
    if json.loads(files.pop("BUILD.json")) != info:
        raise ValueError("bundle metadata changed during verification")
    for relative, data in files.items():
        if info["files"][relative] != {"bytes": len(data), "sha256": native.digest(data)}:
            raise ValueError("bundle payload changed during verification")
        if relative.startswith("Dual.app/"):
            path = root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            path.chmod(0o755 if relative in mac.BINARIES else 0o644)
    # Verify the actual staged app again, not just a separate copy.
    mac.signature_check(root / "Dual.app")
    return info, sums


def smoke(directory, revision, out, timeout):
    out.mkdir(parents=False, exist_ok=False)
    report = {
        "schema": 1, "revision": revision, "host": platform.platform(),
        "status": "failed", "scope": "direct_bundle_executable_window_startup",
        "publication_authorized": False, "full_runtime_verified": False,
        "client_started": False, "window": None,
    }
    result = 1
    try:
        mac.native_host()
        with tempfile.TemporaryDirectory(prefix="dual-macos-smoke-") as temporary:
            root = Path(temporary)
            info, sums = stage_app(directory, root, revision)
            report.update(tree=info["tree"], archive_sha256=sums)
            executable = root / "window-probe"
            subprocess.run(["xcrun", "swiftc", "-module-cache-path", str(root / "swift-cache"),
                            str(PROBE), "-o", str(executable)], check=True, timeout=90)
            # Detect an inaccessible WindowServer before opening the app.
            probe_windows(executable, 0)
            environment = {**os.environ, "DUAL_SETTINGS_PATH": ""}
            with (out / "client.log").open("wb") as log:
                process = subprocess.Popen([str(root / mac.BINARIES[0])], cwd=root,
                                           env=environment, stdout=log, stderr=subprocess.STDOUT)
                report["client_started"] = True
                try:
                    report["window"] = observe(process, lambda pid: probe_windows(executable, pid),
                                               timeout)
                finally:
                    stop(process)
                    report["client_exit_code"] = process.returncode
            report["status"] = "passed"
            result = 0
    except DesktopUnavailable as error:
        report.update(status="blocked", reason=str(error))
        result = 2
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        report.update(status="failed", reason=str(error))
    finally:
        (out / "SMOKE.json").write_bytes(native.json_bytes(report))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--expected-revision", required=True)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--timeout", type=int, default=15)
    args = parser.parse_args()
    if not re.fullmatch(native.SHA, args.expected_revision) or not 3 <= args.timeout <= 60:
        parser.error("require full revision SHA and timeout in [3, 60] seconds")
    try:
        result = smoke(args.directory.resolve(), args.expected_revision, args.out.resolve(), args.timeout)
    except OSError as error:
        parser.exit(1, f"macOS smoke: {error}\n")
    print(f"macOS smoke report: {args.out / 'SMOKE.json'}")
    return result


if __name__ == "__main__":
    raise SystemExit(main())
