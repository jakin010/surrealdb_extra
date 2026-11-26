#!/usr/bin/env python3
"""Caps how many Agent/Task spawns Claude may make per user prompt.

PreToolUse (default): count the spawn, or deny it once CLAUDE_AGENT_LIMIT is reached.
UserPromptSubmit (`reset` argument): zero the counter for the session.
"""
import fcntl
import json
import os
import re
import sys
import tempfile
import time
from pathlib import Path

LIMIT = int(os.environ.get("CLAUDE_AGENT_LIMIT", "10"))
STALE_SECONDS = 2 * 24 * 3600


def main() -> None:
    data = json.load(sys.stdin)
    session = re.sub(r"[^A-Za-z0-9_-]", "", str(data.get("session_id", ""))) or "unknown"
    directory = Path(tempfile.gettempdir()) / "claude-agent-limit"
    directory.mkdir(exist_ok=True)
    reset = len(sys.argv) > 1 and sys.argv[1] == "reset"

    fd = os.open(directory / f"{session}.count", os.O_RDWR | os.O_CREAT)
    with os.fdopen(fd, "r+") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        count = int(f.read().strip() or 0)
        if reset:
            count = 0
        elif count < LIMIT:
            count += 1
        else:
            print(json.dumps({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": (
                    f"Agent limit reached ({LIMIT} per prompt). Finish the remaining work "
                    "directly, or ask the user to raise CLAUDE_AGENT_LIMIT in .claude/settings.json."
                ),
            }}))
            return
        f.seek(0)
        f.truncate()
        f.write(str(count))

    if reset:
        for old in directory.glob("*.count"):
            if time.time() - old.stat().st_mtime > STALE_SECONDS:
                old.unlink(missing_ok=True)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        # Fail open: a broken hook must not block the session.
        pass
