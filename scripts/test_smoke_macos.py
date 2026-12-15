"""Host-independent window startup smoke regression tests."""
import json
import unittest
import tempfile
from pathlib import Path
from unittest.mock import patch, Mock
from subprocess import CompletedProcess

import smoke_macos as smoke


class Clock:
    def __init__(self):
        self.now = 0.0

    def clock(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class Process:
    pid = 123
    returncode = None

    def poll(self):
        return self.returncode


def window(ident=5, width=1280, height=720):
    return {"id": ident, "width": width, "height": height}


class WindowTests(unittest.TestCase):
    def test_only_positive_unique_window_metadata(self):
        self.assertEqual(smoke.parse_windows(json.dumps([window()])), {5: window()})
        for bad in ({}, [window(), window()], [window(ident=True)], [window(width=0)],
                    [window(height=float("inf"))], [window(height=True)], [None],
                    [{"id": 5, "width": 4, "height": 2, "name": "private"}]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                smoke.parse_windows(json.dumps(bad))

    @patch("smoke_macos.subprocess.run")
    def test_unavailable_desktop_is_distinct(self, run):
        run.return_value = CompletedProcess([], 2, "", "WindowServer unavailable")
        with self.assertRaises(smoke.DesktopUnavailable):
            smoke.probe_windows("probe", 0)
        run.return_value = CompletedProcess([], 1, "", "error")
        with self.assertRaises(ValueError):
            smoke.probe_windows("probe", 0)

    def test_sustained_same_window_passes(self):
        clock = Clock()
        result = smoke.observe(Process(), lambda _: {5: window()}, 3,
                               clock=clock.clock, sleep=clock.sleep)
        self.assertEqual(result, window())
        self.assertGreaterEqual(clock.now, 1.0)

    def test_no_window_and_replaced_windows_fail(self):
        for probe in (lambda _: {}, lambda _: {int(clock.now * 4)+1: window(int(clock.now * 4)+1)}):
            clock = Clock()
            with self.assertRaisesRegex(ValueError, "no sustained"):
                smoke.observe(Process(), probe, 3, clock=clock.clock, sleep=clock.sleep)

    def test_disappearance_restarts_dwell(self):
        clock = Clock()
        def probe(_):
            return {} if 0.5 <= clock.now < 1 else {5: window()}
        smoke.observe(Process(), probe, 3, clock=clock.clock, sleep=clock.sleep)
        self.assertEqual(clock.now, 2.0)

    def test_early_exit_is_not_a_pass(self):
        clock, process = Clock(), Process()
        def probe(_):
            process.returncode = 1
            return {5: window()}
        with self.assertRaisesRegex(ValueError, "client exited"):
            smoke.observe(process, probe, 3, clock=clock.clock, sleep=clock.sleep)



class SmokeReportTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.revision = "a" * 40
        self.out = self.base / "result"

    def run_smoke(self, preflight, observed=None):
        process = Mock(pid=123, returncode=-15)
        with (patch("smoke_macos.mac.native_host"),
              patch("smoke_macos.stage_app", return_value=({"tree": "b"*40}, {"bundle": "c"*64})),
              patch("smoke_macos.subprocess.run"),
              patch("smoke_macos.probe_windows", side_effect=preflight),
              patch("smoke_macos.observe", side_effect=observed) as observe,
              patch("smoke_macos.subprocess.Popen", return_value=process) as launch,
              patch("smoke_macos.stop") as stop):
            result = smoke.smoke(self.base, self.revision, self.out, 5)
        data = json.loads((self.out / "SMOKE.json").read_text())
        self.assertFalse(data["publication_authorized"])
        self.assertFalse(data["full_runtime_verified"])
        self.assertEqual(data["revision"], self.revision)
        return result, data, launch, stop, observe, process

    def test_blocked_preflight_does_not_launch(self):
        code, data, launch, stop, observe, _ = self.run_smoke(smoke.DesktopUnavailable("no desktop"))
        self.assertEqual((code, data["status"], data["client_started"]), (2, "blocked", False))
        self.assertFalse((self.out / "client.log").exists())
        launch.assert_not_called()
        stop.assert_not_called()
        observe.assert_not_called()

    def test_success_isolated_config_and_cleanup(self):
        code, data, launch, stop, _, process = self.run_smoke([{}], [window()])
        self.assertEqual((code, data["status"], data["window"]), (0, "passed", window()))
        self.assertEqual(launch.call_args.kwargs["env"]["DUAL_SETTINGS_PATH"], "")
        stop.assert_called_once_with(process)

    def test_failure_after_launch_still_cleans_up(self):
        code, data, launch, stop, _, process = self.run_smoke([{}], ValueError("no window"))
        self.assertEqual((code, data["status"], data["reason"]), (1, "failed", "no window"))
        launch.assert_called_once()
        stop.assert_called_once_with(process)

    def test_existing_output_not_overwritten(self):
        self.out.mkdir()
        original = self.out / "SMOKE.json"
        original.write_text("original")
        with self.assertRaises(FileExistsError):
            smoke.smoke(self.base, self.revision, self.out, 5)
        self.assertEqual(original.read_text(), "original")


if __name__ == "__main__":
    unittest.main()
