import json
import sys


def verified(stats):
    return (
        stats.get("passedTests", 0) >= 1
        and stats.get("failedTests") == 0
        and stats.get("skippedTests") == 0
        and stats.get("expectedFailures", 0) == 0
        and not stats.get("testFailures")
    )


if __name__ == "__main__":
    summary = json.load(sys.stdin)
    if not verified(summary):
        raise SystemExit("iOS UI validation incomplete")
    print("UI tests passed", summary["passedTests"])
