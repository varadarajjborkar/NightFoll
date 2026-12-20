"""Small Hugging Face HTTP helpers for the new-action jobs: ranged reads, tar probing, retrying downloads.

No token is needed for public, ungated datasets (check the `gated` field of /api/datasets/<repo> first). A token file is used
only if HF_TOKEN_FILE is set. Requests back off on 429 and 5xx.
"""
from __future__ import annotations

import http.client
import io
import json
import os
import tarfile
import time
import urllib.error
import urllib.request

UA = "nightfoll-data/1.0"


def _headers(extra: dict | None = None) -> dict:
    h = {"User-Agent": UA, **(extra or {})}
    p = os.environ.get("HF_TOKEN_FILE")
    if p and os.path.exists(p):
        h["Authorization"] = "Bearer " + open(p).read().strip()
    elif os.environ.get("HF_TOKEN"):
        h["Authorization"] = "Bearer " + os.environ["HF_TOKEN"].strip()
    return h


def open_url(url: str, rng: tuple[int, int | None] | None = None, tries: int = 8, timeout: int = 120):
    for i in range(tries):
        h = _headers({"Range": f"bytes={rng[0]}-{'' if rng[1] is None else rng[1]}"} if rng else None)
        try:
            return urllib.request.urlopen(urllib.request.Request(url, headers=h), timeout=timeout)
        except urllib.error.HTTPError as e:
            if e.code in (429, 500, 502, 503, 504):
                time.sleep(min(120, float(e.headers.get("Retry-After") or 5 * (i + 1))))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            time.sleep(5 * (i + 1))
    raise RuntimeError(f"giving up on {url}")


def get_range(url: str, a: int, b: int, tries: int = 8) -> bytes:
    """Ranged GET with retries; a connection cut in the middle of the body (IncompleteRead) is retried like a failed request."""
    want = b - a + 1
    for i in range(tries):
        try:
            with open_url(url, (a, b)) as r:
                data = r.read()
            if len(data) == want or i == tries - 1:
                return data
        except (http.client.HTTPException, OSError, TimeoutError):
            if i == tries - 1:
                raise
        time.sleep(min(60, 3 * (i + 1)))
    raise RuntimeError(f"giving up on {url} {a}-{b}")


def get_json(url: str):
    with open_url(url) as r:
        return json.load(r)


def get_bytes(url: str) -> bytes:
    with open_url(url) as r:
        return r.read()


def api(path: str):
    return get_json("https://huggingface.co/api/" + path)


def api_paged(path: str):
    """All items of a paged HF API listing (follows the Link rel=next header)."""
    import re
    url, out = "https://huggingface.co/api/" + path, []
    while url:
        with open_url(url) as r:
            out += json.load(r)
            m = re.search(r'<([^>]+)>;\s*rel="next"', r.headers.get("Link", ""))
        url = m.group(1) if m else None
    return out


def resolve(repo: str, path: str, rev: str = "main") -> str:
    return f"https://huggingface.co/datasets/{repo}/resolve/{rev}/{path}"


def size_of(url: str) -> int:
    with open_url(url, (0, 0)) as r:
        return int(r.headers["Content-Range"].split("/")[1])


def _valid_header(blk: bytes) -> bool:
    if len(blk) < 512 or blk[257:262] != b"ustar":
        return False
    try:
        chk = int(blk[148:154].strip(b"\0 ") or b"x", 8)
    except ValueError:
        return False
    return chk == sum(blk[:148]) + 8 * 32 + sum(blk[156:512])


def find_member(buf: bytes, start: int = 0) -> int | None:
    """Offset of the first tar header inside buf at or after start whose name is a regular file member and checksum is valid."""
    o = start + (-start % 512)
    while o + 512 <= len(buf):
        blk = buf[o:o + 512]
        if _valid_header(blk) and blk[156:157] in (b"0", b"\0"):
            return o
        o += 512
    return None


def iter_members(buf: bytes, off: int):
    """Yield (name, data) for consecutive regular members of a tar byte string starting at a header offset; stops on truncation."""
    n = len(buf)
    while off + 512 <= n:
        blk = buf[off:off + 512]
        if not _valid_header(blk):
            return
        name = blk[:100].split(b"\0")[0].decode("utf8", "replace")
        size = int(blk[124:136].strip(b"\0 ") or b"0", 8)
        if off + 512 + size > n:
            return
        if blk[156:157] in (b"0", b"\0"):
            yield name, buf[off + 512:off + 512 + size]
        off += 512 + ((size + 511) // 512) * 512


def probe_name(url: str, offset: int, window: int = 2_000_000) -> tuple[int, str] | None:
    """Name of the first tar member starting at or after offset (reads `window` bytes)."""
    offset -= offset % 512
    buf = get_range(url, offset, offset + window - 1)
    # skip macOS "._" AppleDouble entries when reporting a name
    o = find_member(buf)
    while o is not None:
        name = buf[o:o + 100].split(b"\0")[0].decode("utf8", "replace")
        if "/._" not in name and not name.startswith("._"):
            return offset + o, name
        o = find_member(buf, o + 512)
    return None


def find_section_start(url: str, total: int, marker: str, window: int = 2_000_000) -> int:
    """Binary search for the offset where member names start containing `marker` (members before it do not). Names must be ordered."""
    lo, hi = 0, total
    # every offset below is kept a multiple of 512 so that headers sit on block boundaries of the downloaded buffer
    while hi - lo > 8 * window:
        mid = ((lo + hi) // 2) // 512 * 512
        p = probe_name(url, mid, window)
        if p is None or marker in p[1]:
            hi = mid
        else:
            lo = mid
    buf = get_range(url, lo, min(total, hi + window) - 1)
    o = find_member(buf)
    start = None
    while o is not None:
        name = buf[o:o + 100].split(b"\0")[0].decode("utf8", "replace")
        if marker in name:
            start = lo + o
            break
        o = find_member(buf, o + 512)
    return start if start is not None else hi


def stream_tar_prefix(url: str, want, limit: int):
    """Stream the start of a tar over HTTP; yield (name, bytes) for members where want(name) is true, stop after limit yields."""
    got = 0
    with open_url(url) as r:
        tf = tarfile.open(fileobj=r, mode="r|")
        for m in tf:
            if not m.isfile() or not want(m.name):
                continue
            yield m.name, tf.extractfile(m).read()
            got += 1
            if got >= limit:
                return


class HttpFile(io.RawIOBase):
    """Read-only seekable file over HTTP range requests (for zipfile on a remote archive). One instance per thread."""

    def __init__(self, url: str, block: int = 1 << 20):
        super().__init__()
        self.url, self.pos, self.block = url, 0, block
        self.size = size_of(url)
        self._c: tuple[int, bytes] | None = None

    def seekable(self): return True
    def readable(self): return True
    def tell(self): return self.pos

    def seek(self, off, whence=0):
        self.pos = off if whence == 0 else self.pos + off if whence == 1 else self.size + off
        return self.pos

    def read(self, n=-1):
        if n < 0 or self.pos + n > self.size:
            n = self.size - self.pos
        if n <= 0:
            return b""
        if n >= self.block:
            data = get_range(self.url, self.pos, self.pos + n - 1)
        else:
            c = self._c
            if not (c and c[0] <= self.pos and self.pos + n <= c[0] + len(c[1])):
                start = self.pos
                data0 = get_range(self.url, start, min(self.size, start + self.block) - 1)
                self._c = c = (start, data0)
            data = c[1][self.pos - c[0]:self.pos - c[0] + n]
        self.pos += len(data)
        return data

    def readinto(self, b):
        d = self.read(len(b))
        b[:len(d)] = d
        return len(d)


def download(url: str, dest, tries: int = 12, chunk: int = 1 << 24) -> int:
    """Resumable download to a local file (Range from the current size on every retry); returns the size. Skips a complete file."""
    from pathlib import Path
    dest = Path(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    total = size_of(url)
    for i in range(tries):
        have = dest.stat().st_size if dest.exists() else 0
        if have >= total:
            return have
        try:
            with open_url(url, (have, None)) as r, open(dest, "ab") as f:
                while True:
                    b = r.read(chunk)
                    if not b:
                        break
                    f.write(b)
        except (http.client.HTTPException, OSError, TimeoutError):
            time.sleep(min(60, 5 * (i + 1)))
    have = dest.stat().st_size if dest.exists() else 0
    if have < total:
        raise RuntimeError(f"incomplete download {url}: {have}/{total}")
    return have
