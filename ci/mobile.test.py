import asyncio
import os
import runpy
import sys
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch


bench = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts" / "test-mobile.py"))
Failed = bench["CheckFailed"]
package = bench["PACKAGE"]
installed = "/data/app/fixture/base.apk"
digest = "a" * 64


class RunnerChecks(unittest.TestCase):
    def test_runner_pins_the_apps_required_build_and_runtime_dependencies(self):
        root = Path(__file__).resolve().parents[1]
        manifest = tomllib.loads((root / "apps/melody/Cargo.toml").read_text(encoding="utf-8"))
        lock = tomllib.loads((root / "packaging/android/runner.lock").read_text(encoding="utf-8"))
        app, = (item for item in lock["package"] if item["name"] == manifest["package"]["name"])
        pinned = {dep.split()[0] for dep in app["dependencies"]}
        required = set()
        for table in [manifest, *manifest.get("target", {}).values()]:
            for group in ("dependencies", "build-dependencies"):
                for name, specification in table.get(group, {}).items():
                    options = specification if isinstance(specification, dict) else {}
                    if not options.get("optional"):
                        required.add(options.get("package", name))
        self.assertFalse(required - pinned, f"Update packaging/android/runner.lock for {sorted(required - pinned)}")


class DeviceChecks(unittest.TestCase):
    def test_no_hardware_in_ci(self):
        with patch.dict(os.environ, {"CI": "true"}), patch.object(sys, "argv", ["probe", "android", "--sha256", digest]):
            with self.assertRaisesRegex(Failed, "local only"):
                bench["main"]()

    @patch.dict(os.environ, {"ANDROID_SERIAL": "fixture"})
    def test_android_transport_cannot_switch_to_an_emulator(self):
        devices = "fixture device transport_id:2\nemulator-5554 device transport_id:4"
        shell = bench["android_shell"]
        with patch.dict(shell.__globals__, {"adb": lambda *args: "other"}):
            with self.assertRaisesRegex(Failed, "target"):
                shell()
        with patch.dict(shell.__globals__, {"adb": lambda *args: "fixture" if args[0] == "-d" else devices + "\n" + devices}):
            with self.assertRaisesRegex(Failed, "Ambiguous"):
                shell()
        for virtual in ("0", "1"):
            def fake(*args):
                if args[0] == "-d":
                    return "fixture"
                if args[0] == "devices":
                    return devices
                self.assertEqual(args[:3], ("-t", "2", "shell"))
                return "arm64-v8a" if args[-1] == "ro.product.cpu.abi" else virtual

            with patch.dict(shell.__globals__, {"adb": fake}):
                if virtual == "0":
                    self.assertEqual(shell()("getprop", "ro.kernel.qemu"), virtual)
                else:
                    with self.assertRaisesRegex(Failed, "physical"):
                        shell()

    def test_installed_product_must_match(self):
        def shell(*args):
            return "package:" + installed if args[0] == "pm" else digest + "  " + installed

        bench["verify_apk"](shell, digest.upper())
        with self.assertRaises(Failed):
            bench["verify_apk"](shell, "f" * 64)
        bundle = "org.example.app"
        app = {"CFBundleName": "Melody", "CFBundleDisplayName": "Melody",
               "CFBundleShortVersionString": "1.0", "CFBundleVersion": "5"}
        bench["verify_iphone"]({bundle: app}, bundle, "1.0", "5")
        for key in app:
            with self.assertRaises(Failed):
                bench["verify_iphone"]({bundle: {**app, key: "other"}}, bundle, "1.0", "5")
        with self.assertRaises(Failed):
            bench["verify_iphone"]({"org.example.other": app}, bundle, "1.0", "5")

    def test_iphone_observations_require_the_same_process_and_state(self):
        async def notifications():
            yield {"unrelated": "event"}
            yield ("state", [{"pid": 15, "state_description": "Running"}])
            yield ("state", [{"pid": 17, "state_description": "Suspended"}])

        observe = bench["iphone_state"]
        asyncio.run(observe(notifications(), 17, "Suspended"))
        with self.assertRaises(Failed):
            asyncio.run(observe(notifications(), 17, "Running"))

    def test_no_success_after_lock_blank_screen_or_process_replacement(self):
        for condition in ("normal", "locked", "blank", "restarted", "wrong launcher", "still active", "unknown"):
            starts = 0
            active = False

            def shell(*args):
                nonlocal starts, active
                if args[0] == "am":
                    starts += 1
                    active = True
                if args[0] == "input":
                    active = condition == "still active"
                if args[0] == "pidof":
                    return "2" if condition == "restarted" and starts > 1 else "1"
                if args[0] == "cmd":
                    return ("org.example.other" if condition == "wrong launcher" else package) + "/.Main"
                if args[0] == "-tt":
                    label = "" if condition == "blank" and starts == 2 else "Unlock"
                    return f'<hierarchy><node package="{package}" text="{label}"/></hierarchy>'
                if args[:2] == ("dumpsys", "window"):
                    return "" if condition == "locked" else "showing=false\ninputRestricted=false"
                if args[:2] == ("dumpsys", "activity"):
                    if active:
                        return f"topResumedActivity={package}/.Main"
                    return "" if condition == "unknown" else "topResumedActivity=org.example.home/.Home"
                return "mWakefulness=Awake"

            with self.subTest(condition=condition), patch("time.sleep"):
                if condition == "normal":
                    bench["android_resume"](shell)
                    self.assertEqual(starts, 2)
                else:
                    with self.assertRaises(Failed):
                        bench["android_resume"](shell)
                    if condition in ("locked", "wrong launcher"):
                        self.assertEqual(starts, 0)


if __name__ == "__main__":
    unittest.main()
