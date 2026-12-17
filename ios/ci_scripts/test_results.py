import json
import sys


def verified(stats):
    if not isinstance(stats, dict):
        return False
    passed = stats.get("passedTests")
    total = stats.get("totalTestCount", passed)
    other = (stats.get("failedTests"), stats.get("skippedTests"), stats.get("expectedFailures", 0))
    return (
        type(passed) is int and passed >= 2
        and type(total) is int and total == passed
        and all(type(count) is int and count == 0 for count in other)
        and not stats.get("testFailures")
    )


if __name__ == "__main__":
    summary = json.load(sys.stdin)
    if not verified(summary):
        raise SystemExit("iOS UI validation incomplete")
    print("UI tests passed", summary["passedTests"])
