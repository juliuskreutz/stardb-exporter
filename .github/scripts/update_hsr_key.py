"""Adds the key of a new StarRail version to keys/hsr.json. Run by update-hsr-key.yml.

Exporters in use download keys/hsr.json from master, so whatever this writes is
live once pushed. It writes only a complete, checked file, or nothing.

    python update_hsr_key.py --check    # is there a build without a key yet? small requests only
    python update_hsr_key.py            # get its key, if the servers give it out already

.github/hsr-build.json remembers the last build whose key was looked up. A build is
only recorded there once its key is known. Until then, which includes all of the
maintenance, every run tries again.

Exit codes: 0 for done, nothing to do or not ready yet; 1 for a problem to look at.
"""

import base64
import json
import os
import sys

from hsr_dispatch_seed import (
    ASSET, CLIENT_CONFIG, NotReady, SeedError, build_files, derive_key, find_build, gateways, no_key, parse,
)

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
KEYS = os.path.join(ROOT, "keys", "hsr.json")
STATE = os.path.join(ROOT, ".github", "hsr-build.json")


def output(name: str, value: str) -> None:
    """A step output for the workflow."""
    print(f"{name}={value}")
    if path := os.environ.get("GITHUB_OUTPUT"):
        with open(path, "a", encoding="utf-8") as f:
            f.write(f"{name}={value}\n")


def server_key(build: dict) -> tuple[str, bytes]:
    """The key the servers use for a build. Asks all of them, they have to agree."""
    read = build_files(build)
    info = parse(read(ASSET))
    print(f"client {info['build_id']}, dispatch seed {info['dispatch_seed']}")
    found = list(gateways(info, read(CLIENT_CONFIG)))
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


def update(build: dict, state: dict) -> None:
    key_id, key = server_key(build)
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
    with open(STATE, "w", encoding="utf-8", newline="\n") as f:
        json.dump({"tag": build["tag"], "build_id": build["build_id"], "key": key_id}, f, indent=2)
        f.write("\n")


def main() -> int:
    sys.stdout.reconfigure(errors="replace")  # server messages can be Chinese
    try:
        with open(STATE, encoding="utf-8") as f:
            state = json.load(f)
        build = find_build("os")
        new = build["build_id"] != state["build_id"]
        print(f"launcher has {build['tag']} ({build['build_id']}), last done {state['tag']} ({state['build_id']})")
        if "--check" in sys.argv[1:]:
            output("new", str(new).lower())
        elif new:
            update(build, state)
    except NotReady as e:
        print(f"::notice::Not ready, trying again next time: {e}")
    except (SeedError, OSError) as e:
        print(f"::error::{e}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
