import pathlib
import re
import sys

warnings_only = len(sys.argv) > 2
lines = pathlib.Path(sys.argv[1]).read_text(errors="replace").splitlines()
summary = []
for line in lines:
    if line.lstrip().startswith(("export ", "swift-frontend ", "cd /")) and not re.search(r"\.swift:\d+:", line):
        continue
    if re.search(r"(?:password|secret|token|cookie|authorization|signature|environment|launchArguments|setenv)\b", line, re.I):
        continue
    if re.search(r"(?:warning|error):", line, re.I) or (
        not warnings_only and re.search(r"(?:fatal|undefined symbols|test case|failed|ld:|clang:|[a-z]+: (?:error|note)|linking in object|unexpected|encountered|\.swift:[0-9]+:|cannot|go:|panic|\.go:\d+)", line, re.I)
    ):
        line = re.sub(r"[\w./-]*/(?:Users|private|opt|Applications)/\S*/", "", line)
        line = re.sub(r"\b[A-Fa-f0-9-]{24,}\b|\b\d{10,}\b|\b[\w-]{50,}\b", "[redacted]", line)
        line = re.sub(r"https?://[^ ]+", "[address]", line)
        line = re.sub(r"\b(?:[a-f0-9]{4}-){7}[a-f0-9]{4}\b", "[redacted]", line, flags=re.I)
        if line.strip() not in summary:
            summary.append(line.strip()[:320])
for line in summary[:50]:
    print(line)
if not summary and not warnings_only:
    print("Xcode did not complete. No publishable diagnostics.")
