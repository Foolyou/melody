import argparse
import asyncio
import logging
import os
import re
import subprocess
import sys
import time
from xml.etree import ElementTree


PACKAGE = "dev.melody.workstation"
LABELS = ("Unlock", "解锁", "Master password", "主密码", "Create and continue", "创建并继续",
          "Join workspace", "连接已有工作站", "Review invitation", "核对邀请", "Request access", "请求加入", "Inbox", "收件箱")


class CheckFailed(Exception):
    pass


def require(ok, message):
    if not ok:
        raise CheckFailed(message)


def adb(*args):
    result = subprocess.run(
        ["adb", *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        timeout=15, encoding="utf-8", errors="replace",
    )
    require(result.returncode == 0, "ADB failed. Check the USB connection and authorization.")
    return result.stdout.strip()


def android_shell():
    serial = adb("-d", "get-serialno")
    require(serial and serial != "unknown", "Expected one authorized USB phone.")
    require(os.environ.get("ANDROID_SERIAL", serial) == serial, "Configured Android target does not match USB.")
    transports = re.findall(
        rf"^{re.escape(serial)}[ \t]+device[ \t]+.*\btransport_id:(\d+)[ \t]*$",
        adb("devices", "-l"), re.M,
    )
    require(len(transports) == 1, "Ambiguous USB transport.")

    def shell(*args):
        return adb("-t", transports[0], "shell", *args)

    require(shell("getprop", "ro.product.cpu.abi") == "arm64-v8a" and
            all(shell("getprop", prop) in ("", "0") for prop in ("ro.kernel.qemu", "ro.boot.qemu")),
            "Expected a physical ARM64 phone.")
    return shell


def verify_apk(shell, digest):
    require(re.fullmatch(r"[a-fA-F0-9]{64}", digest), "Expected the SHA-256 from the build.")
    apk = re.fullmatch(r"package:(/data/app/[a-zA-Z0-9_=+./~-]+/base\.apk)",
                       shell("pm", "path", "--user", "current", PACKAGE))
    require(apk and ".." not in apk[1], "Expected one installed Melody APK.")
    actual = shell("sha256sum", apk[1]).split()
    require(len(actual) == 2 and actual[0] == digest.lower() and actual[1] == apk[1],
            "Installed APK differs from the recorded build.")


def android_resume(shell):
    launch = ("-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER")
    resolved = shell("cmd", "package", "resolve-activity", "--brief", "--user", "current", *launch, "-p", PACKAGE)
    activity = resolved.splitlines()[-1] if resolved else ""
    require(re.fullmatch(re.escape(PACKAGE) + r"/[.\w]+", activity), "Missing Melody launcher.")

    def unlocked():
        policy = shell("dumpsys", "window", "policy")
        require(re.search(r"(?m)^\s*showing=false\s*$", policy) and
                re.search(r"(?m)^\s*inputRestricted=false\s*$", policy) and
                "mWakefulness=Awake" in shell("dumpsys", "power"), "Check the Android lock screen.")

    def foreground():
        info = shell("dumpsys", "activity", "activities")
        active = [line for line in info.splitlines() if "topResumedActivity=" in line and "/" in line]
        require(len(active) == 1, "Cannot determine the Android foreground activity.")
        return bool(re.search(r"(?<![\w.])" + re.escape(PACKAGE) + "/", active[0]))

    def start():
        unlocked()
        shell("am", "start", "-W", "--user", "current", *launch, "-n", activity)
        time.sleep(1)
        pid = shell("pidof", PACKAGE)
        require(pid.isdigit() and foreground(), "Melody did not enter the foreground.")
        snapshot = shell("-tt", "uiautomator", "dump", "/dev/tty")
        body = snapshot.partition("<hierarchy")[2].partition("</hierarchy>")[0]
        require(body, "Android did not return an accessibility hierarchy.")
        ui = ElementTree.fromstring("<hierarchy" + body + "</hierarchy>")
        require(any(label in node.get(key, "") for node in ui.iter("node") if node.get("package") == PACKAGE
                    for key in ("text", "content-desc") for label in LABELS),
                "Expected a recognizable Melody control on Android.")
        require(foreground(), "Melody lost focus during the Android check.")
        return pid

    first = start()
    shell("input", "keyevent", "KEYCODE_HOME")
    time.sleep(1)
    require(not foreground() and shell("pidof", PACKAGE) == first, "Android did not retain the background process.")
    require(start() == first, "Android restarted Melody during the switch.")


def verify_iphone(rows, bundle, version, build):
    row = (rows or {}).get(bundle, {})
    require(row.get("CFBundleName") == "Melody" and row.get("CFBundleDisplayName") == "Melody",
            "Expected the installed Melody product.")
    require(row.get("CFBundleShortVersionString") == version and row.get("CFBundleVersion") == build,
            "Installed iPhone version or build differs from the recorded build.")


async def iphone_state(events, pid, expected):
    async for event in events:
        if isinstance(event, (tuple, list)) and len(event) == 2 and isinstance(event[1], list):
            for row in event[1]:
                if isinstance(row, dict) and row.get("pid") == pid and row.get("state_description") == expected:
                    return
    raise CheckFailed("iPhone application state unavailable.")


async def iphone_resume(rsd, bundle):
    from pymobiledevice3.remote.core_device.app_service import AppServiceService
    from pymobiledevice3.remote.core_device.hid_service import (
        HID_BUTTON_STATE_DOWN, HID_BUTTON_STATE_UP, IndigoHIDService,
    )
    from pymobiledevice3.services.accessibilityaudit import AccessibilityAudit
    from pymobiledevice3.services.dvt.instruments.dvt_provider import DvtProvider
    from pymobiledevice3.services.dvt.instruments.notifications import Notifications
    from pymobiledevice3.services.notification_proxy import RemoteNotificationProxyService

    async def unlocked():
        async with RemoteNotificationProxyService(rsd) as service:
            require(await service.notify_get_state("com.apple.springboard.lockstate") == 0,
                    "Check the iPhone lock screen.")

    async def start():
        await unlocked()
        async with AppServiceService(rsd) as apps:
            result = await apps.launch_application(bundle, kill_existing=False)
        pid = result.get("processToken", {}).get("processIdentifier")
        require(isinstance(pid, int) and pid > 0, "Missing iPhone process confirmation.")
        await asyncio.sleep(1)
        async with AccessibilityAudit(rsd) as audit:
            try:
                async for element in audit.iter_elements():
                    if any(label in (element.caption or "") for label in LABELS):
                        return pid
            finally:
                await audit.set_app_monitoring_enabled(False)
        raise CheckFailed("Expected a recognizable Melody control on the iPhone.")

    first = await start()
    await unlocked()
    async with DvtProvider(rsd) as provider, Notifications(provider) as events:
        async with IndigoHIDService(rsd) as hid:
            await hid.send_button(0x0C, 0x40, HID_BUTTON_STATE_DOWN)
            try:
                await asyncio.sleep(0.05)
            finally:
                await hid.send_button(0x0C, 0x40, HID_BUTTON_STATE_UP)
        await asyncio.wait_for(iphone_state(events, first, "Suspended"), 15)
        require(await start() == first, "iPhone restarted Melody during the switch.")
        await asyncio.wait_for(iphone_state(events, first, "Running"), 10)


async def iphone(args):
    from pymobiledevice3 import usbmux
    from pymobiledevice3.lockdown import create_using_usbmux
    from pymobiledevice3.remote.userspace_tunnel import UserspaceRsdTunnel
    from pymobiledevice3.services.installation_proxy import InstallationProxyService

    bundle = os.environ.get("MELODY_IOS_BUNDLE_ID", "")
    require(re.fullmatch(r"[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+", bundle), "Set MELODY_IOS_BUNDLE_ID locally.")
    phones = [d for d in await usbmux.list_devices() if d.connection_type == "USB"]
    require(len(phones) == 1, "Expected one USB iPhone.")
    serial = phones[0].serial
    async with await create_using_usbmux(serial=serial, connection_type="USB", autopair=False) as phone:
        require(phone.paired and (phone.product_type or "").startswith("iPhone"), "Expected a trusted iPhone.")
        async with InstallationProxyService(phone) as apps:
            rows = await apps.lookup({
                "BundleIDs": [bundle], "ApplicationType": "User",
                "ReturnAttributes": ["CFBundleName", "CFBundleDisplayName", "CFBundleShortVersionString", "CFBundleVersion"],
            })
        verify_iphone(rows, bundle, args.version, args.build)
        if args.resume:
            async with UserspaceRsdTunnel(serial=serial, autopair=False, remotepairing_fallback=False) as rsd:
                await iphone_resume(rsd, bundle)


def main():
    parser = argparse.ArgumentParser(description="Check an installed Melody build on one authorized USB phone.")
    targets = parser.add_subparsers(dest="target", required=True)
    android = targets.add_parser("android")
    android.add_argument("--sha256", required=True)
    ios = targets.add_parser("ios")
    ios.add_argument("--version", required=True)
    ios.add_argument("--build", required=True)
    for target in (android, ios):
        target.add_argument("--resume", action="store_true", help="Launch Melody, press Home and reactivate it.")
    args = parser.parse_args()
    require(not (os.environ.get("CI") or os.environ.get("GITHUB_ACTIONS")), "Physical device checks are local only.")
    if args.target == "android":
        shell = android_shell()
        verify_apk(shell, args.sha256)
        if args.resume:
            android_resume(shell)
    else:
        asyncio.run(asyncio.wait_for(iphone(args), 60))
    print("Installed build matched.", "Home and reactivation checks passed." if args.resume else "Interaction not run.")


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        main()
    except CheckFailed as error:
        sys.exit(str(error))
    except ImportError:
        sys.exit("Use the local iPhone environment with pymobiledevice3 installed.")
    except FileNotFoundError:
        sys.exit("Check local device tools.")
    except Exception:
        sys.exit("Device check incomplete. Verify the device connection and developer tools.")
