import pathlib
import sys
import threading
import time

started = time.monotonic()
complete = threading.Event()
stage = "Preparing Xcode build"
phases = [
    ("PhaseScriptExecution Build", "Compiling Rust client and generating assets"),
    ("SwiftCompile ", "Compiling Apple host"),
    ("Ld ", "Linking Apple targets"),
    ("Starting test", "Starting XCTest"),
    ("Testing started", "Starting XCTest"),
    ("Test Suite ", "Running iPhone tests"),
    ("Test Case '-[MelodyUITests.MelodyUITests testInvitationSurvivesSwitchAndClearsOnExit]' started", "Checking invitation after app switch"),
    ("Test Case '-[MelodyUITests.MelodyUITests testServerConstraintKeepsInvitationSeparate]' started", "Checking optional server address"),
    ("Test Case '-[MelodyUITests.MelodyUITests testRelaunchLocksVaultAndClearsInvitation]' started", "Checking locked relaunch"),
    ("Test Case ", "Running iPhone tests"),
    ("Touch ", "Assembling application"),
]


def show():
    print(f"Melody · {stage} · {int(time.monotonic() - started)}s", flush=True)


def heartbeat():
    while not complete.wait(90):
        show()


show()
threading.Thread(target=heartbeat, daemon=True).start()
try:
    with pathlib.Path(sys.argv[1]).open("wb") as log:
        for raw in sys.stdin.buffer:
            log.write(raw)
            line = raw.decode(errors="replace").lstrip()
            for prefix, name in phases:
                if line.startswith(prefix):
                    if stage != name:
                        stage = name
                        show()
                    break
finally:
    complete.set()
