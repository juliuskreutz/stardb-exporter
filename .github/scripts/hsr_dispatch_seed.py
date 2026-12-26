"""StarRail dispatch seed (the `dispatch_seed` parameter of query_gateway), statically.

The seed ships in StarRail_Data/StreamingAssets/BinaryVersion.bytes, which the
game loads into RPG.GameCore.VersionData (field DispatchSeed). This fetches that
one file from the launcher's chunk CDN: the build's file manifest (~8 MB), then
the file's own chunk (a few hundred bytes). Nothing else is downloaded, and the
game does not need to be installed.

    python hsr_dispatch_seed.py                       # current global version
    python hsr_dispatch_seed.py --region cn
    python hsr_dispatch_seed.py --version 4.7.0       # an older one the CDN still has
    python hsr_dispatch_seed.py --pre                 # pre-download, when there is one
    python hsr_dispatch_seed.py --file <BinaryVersion.bytes | game folder>   # offline
    python hsr_dispatch_seed.py --json
    python hsr_dispatch_seed.py --gateway [--server eur]   # also ask query_gateway
    python hsr_dispatch_seed.py --key     [--server eur]   # "<id>": "<base64 packet key>"

--gateway goes on to the servers, as the game does at login (no account needed):
query_dispatch (hosts from ClientConfig.bytes) lists the servers, then each
query_gateway returns that server's key seed, an "Ec2b" blob (2076 bytes). Both
answers are base64 of a protobuf. Field numbers may be reshuffled between
versions, so the key seed is recognised by its content (field 555 on 4.8.0).
During maintenance, or before a version is live, the answer has no key seed.

--key derives the packet key from the first server that has a key seed (on 4.8.0
every server's seed, CN included, derives the same key). It needs the ec2b module:
pip install git+https://github.com/GrownNed/ec2b.py

Needs Python 3.14+, or `pip install zstandard` on older ones (not for --file).
"""

import argparse
import base64
import hashlib
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

ASSET = "StarRail_Data/StreamingAssets/BinaryVersion.bytes"
CLIENT_CONFIG = "StarRail_Data/StreamingAssets/ClientConfig.bytes"
REGIONS = {
    "os": {
        "branches": "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameBranches",
        "build": "https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild",
        "launcher_id": "VYTpXlbWo8",
        "game_id": "4ziysqXOQ8",
        "plat_app": "ddxf6vlr1reo",
    },
    "cn": {
        "branches": "https://hyp-api.mihoyo.com/hyp/hyp-connect/api/getGameBranches",
        "build": "https://api-takumi.mihoyo.com/downloader/sophon_chunk/api/getBuild",
        "launcher_id": "jGHBHlcOq1",
        "game_id": "64kMb5iAWu",
        "plat_app": "ddxf5qt290cg",
    },
}


class SeedError(Exception):
    pass


class NotReady(SeedError):
    """The servers answered, but give out no key for this version (maintenance, not live yet)."""


class Unreachable(SeedError):
    """None of the servers could be reached."""


# --- download -----------------------------------------------------------------


def http_get(url: str) -> bytes:
    for wait in (2, 5, None):
        try:
            with urllib.request.urlopen(url, timeout=60) as r:
                return r.read()
        except OSError as e:
            lasting = isinstance(e, urllib.error.HTTPError) and e.code < 500
            if lasting or wait is None:
                raise
            time.sleep(wait)


def api(url: str, params: dict) -> dict:
    r = json.loads(http_get(url + "?" + urllib.parse.urlencode(params)))
    if r.get("retcode") != 0:
        raise SeedError(f"{url.rsplit('/', 1)[-1]}: {r.get('message')} (retcode {r.get('retcode')})")
    return r["data"]


def zstd_decompressor():
    try:
        from compression import zstd  # Python 3.14+
        return zstd.decompress
    except ImportError:
        pass
    try:
        import zstandard
    except ImportError:
        raise SeedError("zstd support missing: pip install zstandard") from None
    return lambda data: zstandard.ZstdDecompressor().decompressobj().decompress(data)


def check_md5(what: str, data: bytes, want: str) -> None:
    got = hashlib.md5(data).hexdigest()
    if got != want.lower():
        raise SeedError(f"{what}: MD5 {got}, expected {want}")


def pb_fields(buf: bytes):
    """(field number, value) of one protobuf message; varint and length-delimited only."""
    i, n = 0, len(buf)

    def varint() -> int:
        nonlocal i
        v = shift = 0
        while True:
            b = buf[i]
            i += 1
            v |= (b & 0x7F) << shift
            if b < 0x80:
                return v
            shift += 7

    while i < n:
        tag = varint()
        if tag & 7 == 0:
            yield tag >> 3, varint()
        elif tag & 7 == 2:
            size = varint()
            if i + size > n:
                raise SeedError("manifest: truncated field")
            yield tag >> 3, buf[i:i + size]
            i += size
        else:
            raise SeedError(f"manifest: unexpected wire type {tag & 7}")


def fetch_asset(manifest: bytes, name: str, chunk_url, unzstd) -> bytes:
    """One file of a manifest. Asset: 1 name, 2 chunks, 4 size, 5 md5.
    Chunk: 1 name, 2 md5 (decompressed), 3 offset in file."""
    for num, raw in pb_fields(manifest):
        if num != 1:
            continue
        asset = list(pb_fields(raw))
        single = dict(asset)
        if single.get(1) != name.encode():
            continue
        out = bytearray(single.get(4, 0))
        for num2, raw2 in asset:
            if num2 != 2:
                continue
            c = dict(pb_fields(raw2))
            data = unzstd(http_get(chunk_url(c[1].decode())))
            check_md5("chunk", data, c[2].decode())
            off = c.get(3, 0)
            out[off:off + len(data)] = data
        check_md5(name, bytes(out), single[5].decode())
        return bytes(out)
    raise SeedError(f"{name} is not in the manifest")


def find_build(region: str, version: str | None = None, pre: bool = False) -> dict:
    """The launcher's description of a build: build_id, tag, manifests. Small."""
    r = REGIONS[region]
    branches = api(r["branches"], {"launcher_id": r["launcher_id"], "game_ids[]": r["game_id"]})
    branch = branches["game_branches"][0]["pre_download" if pre else "main"]
    if not branch:
        raise SeedError("no pre-download is available right now")
    params = {
        "branch": branch["branch"],
        "package_id": branch["package_id"],
        "password": branch["password"],
        "plat_app": r["plat_app"],
    }
    if not pre:
        params["tag"] = version or branch["tag"]
    try:
        return api(r["build"], params)
    except SeedError as e:
        raise SeedError(f"build {params.get('tag', 'pre-download')}: {e}") from None


def build_files(build: dict):
    """A function name -> bytes over the files of a build. Downloads its manifest."""
    unzstd = zstd_decompressor()  # first: fail before downloading anything
    entry = next((m for m in build["manifests"] if m["matching_field"] == "game"), None)
    if not entry:
        raise SeedError("the build has no 'game' manifest")

    def url(where: str, name: str) -> str:
        d = entry[where]
        return f"{d['url_prefix']}/{name}" + (f"?{d['url_suffix']}" if d["url_suffix"] else "")

    manifest = unzstd(http_get(url("manifest_download", entry["manifest"]["id"])))
    check_md5("manifest", manifest, entry["manifest"]["checksum"])
    return lambda asset: fetch_asset(manifest, asset, lambda name: url("chunk_download", name), unzstd)


# --- parse --------------------------------------------------------------------


def parse(data: bytes) -> dict:
    """Strings are u16 big-endian length + bytes. The seed (10 hex digits) is the
    string right before the build id, whose text starts with the build time."""
    hits = []
    for m in re.finditer(rb"(?=\x00\x0a([0-9a-f]{10})(..))", data, re.S):
        at = m.end(2)
        build_id = data[at:at + int.from_bytes(m[2], "big")]
        if re.match(rb"\d{8}-\d{4}-", build_id):
            hits.append({"dispatch_seed": m[1].decode(), "build_id": build_id.decode("ascii", "replace")})
    if len(hits) != 1:
        raise SeedError(f"BinaryVersion.bytes: {len(hits)} seed candidates, expected 1 - did the format change?")
    return hits[0]


# --- gateway ------------------------------------------------------------------


def query(url: str, params: dict) -> tuple[str, list]:
    """(full URL, decoded fields) of a dispatch request."""
    full = url + "?" + urllib.parse.urlencode(params)
    body = http_get(full)
    try:
        return full, list(pb_fields(base64.b64decode(body, validate=True)))
    except (ValueError, IndexError, SeedError):
        raise SeedError(f"{full}: unexpected answer {body[:80]!r}") from None


def texts(fields: list) -> list[str]:
    return [v.decode("utf-8", "replace") for _, v in fields if isinstance(v, bytes)]


def gateways(info: dict, client_config: bytes, server: str | None = None):
    """Yields each server with its key_seed, or None and the reason in `error`."""
    m = re.search(r"-((?:OS|CN)[A-Z]+[A-Za-z]+\d+\.\d+\.\d+)-", info["build_id"])
    if not m:
        raise SeedError(f"no version string in build id {info['build_id']}")
    version = m[1]
    hosts = [u.decode() for u in re.findall(rb"https://[\w./-]+/query_dispatch", client_config)]
    if not hosts:
        raise SeedError("no query_dispatch URL in ClientConfig.bytes")
    _, fields = query(hosts[0], {"version": version, "is_new_format": 1})
    # 1 name, 3 gateway URL, 5 title, 7 backup URL
    servers = [dict(pb_fields(raw)) for num, raw in fields if num == 4 and isinstance(raw, bytes)]
    if not servers:
        raise NotReady(f"query_dispatch lists no servers for {version}: {texts(fields)[:4]}")
    names = [srv[1].decode() for srv in servers]
    if server and not any(server in n for n in names):
        raise SeedError(f"no server matches {server!r}: {', '.join(names)}")
    for name, srv in zip(names, servers):
        if server and server not in name:
            continue
        # the minimum: without platform_type the answer has no key seed
        params = {"version": version, "platform_type": 3, "dispatch_seed": info["dispatch_seed"]}
        out = {"server": name, "url": srv[3].decode() + "?" + urllib.parse.urlencode(params), "key_seed": None}
        try:
            _, answer = query(srv[3].decode(), params)
        except OSError as e:
            yield {**out, "error": str(e), "unreachable": True}
            continue
        keys = [t for t in texts(answer) if t.startswith("RWMyY")]  # base64 of "Ec2b"
        if not keys:
            yield {**out, "error": " | ".join(t for t in texts(answer) if not t.startswith("http"))[:200]}
        elif len(keys) > 1 or len(base64.b64decode(keys[0])) != 2076:
            raise SeedError(f"{name}: unexpected key seed, {len(keys)} of {[len(k) for k in keys]} characters")
        else:
            yield {**out, "key_seed": keys[0]}


def no_key(found: list[dict]) -> SeedError:
    """The error for servers none of which gave a key seed."""
    why = "; ".join(f"{g['server']}: {g['error']}" for g in found)
    if all(g.get("unreachable") for g in found):
        return Unreachable(f"no server could be reached ({why})")
    return NotReady(f"no key seed yet ({why})")


def derive_key(key_seed: str) -> tuple[str, bytes]:
    """(id, 4096-byte packet key) of a key seed. The id is the key's first 4 bytes."""
    try:
        import ec2b
    except ImportError:
        raise SeedError("ec2b missing: pip install git+https://github.com/GrownNed/ec2b.py") from None
    key = ec2b.derive(base64.b64decode(key_seed))
    if len(key) != 4096:
        raise SeedError(f"derived a key of {len(key)} bytes, expected 4096")
    return str(int.from_bytes(key[:4], "big")), key


def main() -> int:
    sys.stdout.reconfigure(errors="replace")  # server messages can be Chinese
    ap = argparse.ArgumentParser(description="StarRail dispatch seed from the launcher CDN or a local file")
    ap.add_argument("--region", choices=REGIONS, default="os")
    src = ap.add_mutually_exclusive_group()
    src.add_argument("--version", help="x.y.z (default: current)")
    src.add_argument("--pre", action="store_true", help="the pre-download build")
    src.add_argument("--file", help="a BinaryVersion.bytes or a game folder; no network")
    ap.add_argument("--gateway", action="store_true", help="also fetch each server's key seed from query_gateway")
    ap.add_argument("--key", action="store_true", help="also derive the packet key")
    ap.add_argument("--server", help="with --gateway or --key: only servers whose name contains this")
    ap.add_argument("--json", action="store_true", help="print everything as JSON")
    a = ap.parse_args()
    try:
        if a.file:
            path = os.path.join(a.file, ASSET) if os.path.isdir(a.file) else a.file

            def read(asset: str) -> bytes:
                # the two files sit side by side
                p = path if asset == ASSET else os.path.join(os.path.dirname(path), os.path.basename(asset))
                with open(p, "rb") as f:
                    return f.read()
        else:
            read = build_files(find_build(a.region, a.version, a.pre))
        info = parse(read(ASSET))
        if a.gateway or a.key:
            found = []
            for g in gateways(info, read(CLIENT_CONFIG), a.server):
                found.append(g)
                if g["key_seed"] and not a.gateway:
                    break  # one is enough for the key
            seeds = [g["key_seed"] for g in found if g["key_seed"]]
            if not seeds:
                raise no_key(found)
            if a.gateway:
                info["gateways"] = found
            if a.key:
                key_id, key = derive_key(seeds[0])
                info["key"] = {key_id: base64.b64encode(key).decode()}
    except (SeedError, OSError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    if a.json:
        print(json.dumps(info, indent=2 if a.gateway else None))
        return 0
    if a.key and not a.gateway:
        print(json.dumps(info["key"])[1:-1])  # a line for a key file
        return 0
    print(info["dispatch_seed"])
    for g in info.get("gateways", []):
        print(f"\n{g['server']}\n{g['url']}\n{g['key_seed'] or 'no key seed: ' + g['error']}")
    if a.key:
        print("\n" + json.dumps(info["key"])[1:-1])
    return 0


if __name__ == "__main__":
    sys.exit(main())
