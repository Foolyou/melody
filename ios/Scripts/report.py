import json
import os
import pathlib
import re
import sys

log = pathlib.Path(sys.argv[1]).read_text(errors="replace")
summary = []
for line in log.splitlines():
    if line.lstrip().startswith(("export ", "swift-frontend ", "cd /", "Ld ")):
        continue
    if re.search(r"(?:password|secret|cookie|authorization|environment|launchArguments|setenv|Bearer|token)\b", line, re.I):
        continue
    if not re.search(r"(?:error(?:\[E\d+\])?:|fatal|undefined symbols|test case|failed|ld:|clang:|linking in object|unexpected|\.swift:\d+:|\.rs:\d+:|cannot|panic|not found|referenced from|could not|permission denied|assertion)", line, re.I):
        continue
    line = re.sub(r"[\w./-]*/(?:Users|private|opt|Applications|Volumes|var|tmp)/\S*/", "", line)
    line = re.sub(r"\b[A-Fa-f0-9-]{24,}\b|\b\d{10,}\b|\b[\w-]{50,}\b", "[redacted]", line)
    line = re.sub(r"https?://[^ ]+|[\w.+-]+@[\w.-]+|\b(?:\d{1,3}\.){3}\d{1,3}\b", "[address]", line)
    if line.strip() not in summary:
        summary.append(line.strip()[:300])
for line in summary[:45]:
    print("diagnostic", line)
if not summary:
    print("No publishable diagnostics.")
if len(sys.argv) == 3:
    path = pathlib.Path(sys.argv[2])
    if path.is_file() and path.stat().st_size:
        results = json.loads(path.read_text())
        for failure in results.get("testFailures", []):
            for name, number in re.findall(r"(MelodyUITests.swift):(\d+)", str(failure)):
                print("UI test location", name, number)
        counts = [results.get(k) for k in ("totalTestCount", "passedTests", "failedTests", "skippedTests")]
        accessibility_timeouts = (
            'XCTDaemonErrorDomain Code=18 "Timed out waiting for AX loaded notification"',
            'com.apple.dt.XCTest.XCTFuture Code=1000 "Timed out while loading Accessibility."',
        )
        if (
            all(type(value) is int and value == 0 for value in counts)
            and not results.get("testFailures") and not results.get("expectedFailures")
            and any(timeout in log for timeout in accessibility_timeouts)
            and "failed to initialize for ui testing" in log.lower()
            and not re.search(r"\btest (?:case|suite)\b|assertion|\.swift:\d+|fatal error", log, re.I)
        ):
            sys.exit(os.EX_TEMPFAIL)
