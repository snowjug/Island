"""A Claude Code hook call through the package's alias, exactly as the agent would make it.

    python store/test_hook.py <alias exe> <the package's attese folder>
"""
import json, os, pathlib, subprocess, sys

alias, notes = sys.argv[1], pathlib.Path(sys.argv[2])
said = json.dumps({"session_id": "s-1", "cwd": "C:\\work", "transcript_path": "C:\\d.jsonl", "hook_event_name": "PermissionRequest"})


def hook(what):
    r = subprocess.run([alias, "--agente", "claude", what], input=said.encode(), capture_output=True, timeout=60)
    assert r.returncode == 0 and not r.stdout and not r.stderr, r


def read():
    return [json.loads(p.read_bytes()) for p in notes.glob("*.json")]


hook("chiede")
found = read()
# The note must name the caller (this script) as the waiting agent, or the notch would drop it
assert len(found) == 1 and found[0]["cartella"] == "C:\\work" and found[0]["pid"] == os.getpid(), (found, os.getpid())
hook("fine")
assert read() == [], read()
print("hook through the alias: ok")
