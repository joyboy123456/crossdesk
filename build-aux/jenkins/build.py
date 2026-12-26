"""Submit a verified snapshot to the loopback-only Jenkins and collect that run."""
import base64
import fcntl
import hashlib
import json
from pathlib import Path
import shutil
import sys
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
BASE = "http://controller:8080"
JOB = "/job/CrossDesk-Windows"


def main(digest, base, publish):
    if len(base) != 40 or any(c not in "0123456789abcdef" for c in base):
        raise ValueError("Invalid base revision")
    if publish not in ("true", "false"):
        raise ValueError("Invalid publish option")
    source = ROOT / "source"
    if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
        raise ValueError("Invalid snapshot digest")
    snapshot = source / digest
    if hashlib.sha256(snapshot.read_bytes()).hexdigest() != digest:
        raise ValueError("Source checksum mismatch")
    lock = (ROOT / "out/build.lock").open("a")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    snapshot.replace(source / "windows.tar.gz")
    (source / "base.txt").write_text(base + "\n")

    token = sys.stdin.buffer.read().strip()
    auth = base64.b64encode(b"admin:" + token).decode()
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    client.addheaders = [("Authorization", "Basic " + auth)]

    def get(path):
        with client.open(BASE + path, timeout=30) as response:
            return json.load(response)

    request = urllib.request.Request(BASE + JOB + "/buildWithParameters",
                                     data=f"PUBLISH={publish}".encode())
    with client.open(request, timeout=30) as response:
        queue = response.headers["Location"].split("/queue/item/")[1].strip("/")
    for _ in range(90):
        item = get(f"/queue/item/{queue}/api/json")
        if item.get("cancelled"):
            raise RuntimeError("Build cancelled")
        if "executable" in item:
            break
        time.sleep(2)
    else:
        raise TimeoutError("Jenkins queue timeout")
    number = item["executable"]["number"]
    run = f"{JOB}/{number}"
    print(f"Jenkins #{number}  {digest}", file=sys.stderr, flush=True)
    for attempt in range(600):
        status = get(run + "/api/json")["result"]
        if status:
            break
        if attempt and attempt % 12 == 0:
            print(f"Jenkins #{number}: building ({attempt // 12} min)", file=sys.stderr, flush=True)
        time.sleep(5)
    if status != "SUCCESS":
        raise RuntimeError(f"Build #{number} {status or 'timed out'}: {run}/console")
    out = ROOT / "out" / str(number)
    out.mkdir(parents=True, exist_ok=True)
    for name in ["CrossDesk-Setup-x86_64.exe", "crossdesk-windows-x86_64.zip", "SHA256SUMS.txt"]:
        with client.open(BASE + run + "/artifact/" + name, timeout=90) as response:
            with (out / name).open("wb") as dest:
                shutil.copyfileobj(response, dest)
    print(number)


if __name__ == "__main__":
    main(*sys.argv[1:])
