"""Adds the key of a new StarRail version to keys/hsr.json. Run by update-hsr-key.yml.

Exporters in use download keys/hsr.json from master, so whatever this writes is
live once pushed. It writes only a complete, checked file, or nothing.

    python update_hsr_key.py --check    # is there a build without a key yet? small requests only
    python update_hsr_key.py            # get its key, if the servers give it out already
    python update_hsr_key.py --wait     # get its key, trying for hours until they do

.github/hsr-build.json remembers the last build whose key was looked up. A build is
only recorded there once its key is known. Until then, which includes all of the
maintenance, every run tries again.

GitHub skips many scheduled runs, so with --wait a run that finds a new build stays
until the key is out. This happens once per build: if the key still isn't out at the
end, the build is recorded as "waited", and later runs only try once each.

Exit codes: 0 for done, nothing to do or not ready yet; 1 for a problem to look at.
"""

import base64
import json
import os
import subprocess
import sys
import time

from hsr_dispatch_seed import (
    ASSET, CLIENT_CONFIG, NotReady, SeedError, Unreachable, build_files, derive_key, find_build, gateways, no_key,
    parse,
)

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
KEYS = os.path.join(ROOT, "keys", "hsr.json")
STATE = os.path.join(ROOT, ".github", "hsr-build.json")

# seconds, --wait. The workflow's timeout has to be longer, and GitHub stops a job after 6 hours
WAIT = 5 * 60 * 60
RETRY = 10 * 60


def output(name: str, value: str) -> None:
    """A step output for the workflow."""
    print(f"{name}={value}")
    if path := os.environ.get("GITHUB_OUTPUT"):
        with open(path, "a", encoding="utf-8") as f:
            f.write(f"{name}={value}\n")


def read_client(build: dict) -> tuple[dict, bytes]:
    """What server_key needs from the files of a build. Downloads its manifest."""
    read = build_files(build)
    info = parse(read(ASSET))
    print(f"client {info['build_id']}, dispatch seed {info['dispatch_seed']}")
    return info, read(CLIENT_CONFIG)


def server_key(info: dict, client_config: bytes) -> tuple[str, bytes]:
    """The key the servers use for a build. Asks all of them, they have to agree."""
    found = list(gateways(info, client_config))
    for g in found:
        print(f"  {g['server']}: {'key seed' if g['key_seed'] else g['error']}")
    keys = dict(derive_key(g["key_seed"]) for g in found if g["key_seed"])
    if not keys:
        raise no_key(found)
    if len(keys) > 1:
        raise SeedError(f"the servers have different keys: {', '.join(keys)}")
    return next(iter(keys.items()))


def add_key(key_id: str, key: bytes) -> None:
    """Append a key, leaving every other byte of the file as it is."""
    with open(KEYS, encoding="utf-8", newline="") as f:
        text = f.read()
    old = json.loads(text)
    newline = "\r\n" if "\r\n" in text else "\n"
    end = text.rindex("}")
    head = text[:end].rstrip()
    entry = json.dumps({key_id: base64.b64encode(key).decode()})[1:-1]
    text = f"{head},{newline}  {entry}{newline}{text[end:]}"
    # the last key wins in the exporter, and one malformed key makes it reject them all
    new = json.loads(text)
    if list(new)[:-1] != list(old) or any(new[k] != old[k] for k in old):
        raise SeedError("adding the key would change the existing ones")
    if any(len(base64.b64decode(k, validate=True)) != 4096 for k in new.values()):
        raise SeedError("keys/hsr.json has a malformed key")
    with open(KEYS, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def write_state(state: dict) -> None:
    with open(STATE, "w", encoding="utf-8", newline="\n") as f:
        json.dump(state, f, indent=2)
        f.write("\n")


def save(build: dict, state: dict, key_id: str, key: bytes) -> None:
    with open(KEYS, encoding="utf-8") as f:
        known = json.load(f)
    if key_id not in known:
        add_key(key_id, key)
        output("message", f"hsr: add {build['tag']} key")
    elif build["tag"] != state["tag"] and key_id == state["key"]:
        # every version so far had its own key, so the servers aren't updated yet
        raise NotReady(f"the servers still have the key of {state['tag']}")
    else:
        # a rebuild of the same version, or somebody added the key by hand
        output("message", f"hsr: {build['tag']} key is already there")
    write_state({"tag": build["tag"], "build_id": build["build_id"], "key": key_id})


def pull() -> None:
    """Somebody may have pushed, even this key, since the checkout hours ago."""
    if subprocess.run(["git", "pull", "--ff-only"], cwd=ROOT).returncode:
        raise OSError("git pull failed")


def wait(build: dict, state: dict) -> None:
    """Try until the key is out, or for WAIT seconds."""
    end = time.monotonic() + WAIT
    client = None
    while True:
        try:
            latest = find_build("os")
            if latest["build_id"] == state["build_id"]:
                print("the launcher is back to the last done build")
                return
            if latest["build_id"] != build["build_id"]:
                build, client = latest, None
                print(f"launcher now has {build['tag']} ({build['build_id']})")
            client = client or read_client(build)
            found = server_key(*client)
            pull()
            save(build, state, *found)
            return
        except (NotReady, Unreachable, OSError) as e:
            error = e
        if time.monotonic() + RETRY > end:
            break
        print(f"Not ready, trying again in {RETRY // 60} minutes: {error}")
        time.sleep(RETRY)
    print(f"::warning::No key after {WAIT // 3600} hours, from now on every run tries once: {error}")
    write_state({**state, "waited": build["build_id"]})
    output("message", f"hsr: stop waiting for the {build['tag']} key")


def main() -> int:
    # server messages can be Chinese, and the log should show each try of --wait right away
    sys.stdout.reconfigure(errors="replace", line_buffering=True)
    try:
        with open(STATE, encoding="utf-8") as f:
            state = json.load(f)
        build = find_build("os")
        new = build["build_id"] != state["build_id"]
        print(f"launcher has {build['tag']} ({build['build_id']}), last done {state['tag']} ({state['build_id']})")
        if "--check" in sys.argv[1:]:
            output("new", str(new).lower())
        elif new and "--wait" in sys.argv[1:] and state.get("waited") != build["build_id"]:
            wait(build, state)
        elif new:
            save(build, state, *server_key(*read_client(build)))
    except NotReady as e:
        print(f"::notice::Not ready, trying again next time: {e}")
    except (SeedError, OSError) as e:
        print(f"::error::{e}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
